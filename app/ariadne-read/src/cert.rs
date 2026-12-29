//! 证书、证书请求、吊销列表（`.cer`、`.crt`、`.pem`、`.p7b`、`.csr`、`.crl`）：写明颁发给谁、
//! 谁颁发的、什么时候到期、做什么用。只显示内容，不验证真假；私钥只说有，不显示。

use std::fmt::Write as _;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ariadne_lang::{t, tf};
use sha1::Digest as _;
use specular_core::Source;
use specular_decode::{Result, Session};

use crate::mail::sealed::{Piece, piece};
use crate::mail::view::{STYLE, apart, linked, row};
use crate::mail::{Page, print};
use crate::office::xml::escape;

/// 吊销列表最多列出多少张。
const REVOKED: usize = 5000;
/// 一个文件里最多多少样。
const MOST: usize = 2000;

pub fn is(ext: &str) -> bool {
    matches!(
        ext,
        "cer" | "crt" | "der" | "pem" | "p7b" | "p7c" | "csr" | "p10" | "crl"
    )
}

/// 文件里的一样东西。
enum Thing {
    Cert(Vec<u8>),
    Request(Vec<u8>),
    Revoked(Vec<u8>),
    Public(Vec<u8>),
    /// 私钥：什么写法、加没加密。
    Private(String, bool),
}

/// 逐个取出里面的几段。
struct Parts<'a>(&'a [u8]);

impl<'a> Iterator for Parts<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        let p = piece(self.0, 0)?;
        self.0 = p.rest;
        Some(p)
    }
}

/// 外面是一个序列，拆成里面的几段。
fn split(b: &[u8]) -> Option<Vec<Piece<'_>>> {
    let p = piece(b, 0).filter(|p| p.kind == 0x30)?;
    Some(Parts(p.body).collect())
}

/// `1.2.840.113549`。
fn number(b: &[u8]) -> String {
    let mut out = String::new();
    let mut n = 0u64;
    for c in b {
        n = n << 7 | u64::from(c & 0x7F);
        if c & 0x80 != 0 {
            continue;
        }
        if out.is_empty() {
            let first = (n / 40).min(2);
            let _ = write!(out, "{first}.{}", n - first * 40);
        } else {
            let _ = write!(out, ".{n}");
        }
        n = 0;
    }
    out
}

fn text(p: &Piece<'_>) -> String {
    match p.kind {
        // 每个字两个字节。
        0x1E => {
            let units = p.body.as_chunks::<2>().0;
            let units: Vec<u16> = units.iter().map(|c| u16::from_be_bytes(*c)).collect();
            String::from_utf16_lossy(&units)
        }
        0x1C => {
            let all = p.body.as_chunks::<4>().0.iter();
            all.filter_map(|c| char::from_u32(u32::from_be_bytes(*c)))
                .collect()
        }
        _ => match std::str::from_utf8(p.body) {
            Ok(s) => s.to_owned(),
            // 老证书里多半是西欧的字。
            Err(_) => p.body.iter().map(|c| char::from(*c)).collect(),
        },
    }
}

/// 一个名字：`CN=…, O=…`，和拿来当标题的那一段。
#[derive(Default)]
struct Name {
    whole: String,
    short: String,
}

fn name(b: &[u8]) -> Name {
    let mut out = Vec::new();
    let mut best: Option<(usize, String)> = None;
    for set in Parts(b) {
        for one in Parts(set.body) {
            let mut own = Parts(one.body);
            let (Some(id), Some(v)) = (own.next(), own.next()) else {
                continue;
            };
            let id = number(id.body);
            let (label, rank) = match &*id {
                "2.5.4.3" => ("CN", 0),
                "2.5.4.10" => ("O", 1),
                "2.5.4.11" => ("OU", 2),
                "2.5.4.6" => ("C", 9),
                "2.5.4.7" => ("L", 9),
                "2.5.4.8" => ("ST", 9),
                "2.5.4.9" => ("STREET", 9),
                "2.5.4.4" => ("SN", 9),
                "2.5.4.42" => ("GN", 9),
                "2.5.4.5" => ("SERIALNUMBER", 9),
                "2.5.4.12" => ("T", 9),
                "1.2.840.113549.1.9.1" => ("E", 3),
                "0.9.2342.19200300.100.1.25" => ("DC", 9),
                "0.9.2342.19200300.100.1.1" => ("UID", 4),
                _ => (&*id, 9),
            };
            let v = text(&v);
            out.push(format!("{label}={v}"));
            if best.as_ref().is_none_or(|b| rank < b.0) {
                best = Some((rank, v));
            }
        }
    }
    Name {
        whole: out.join("\n"),
        short: best.map(|b| b.1).unwrap_or_default(),
    }
}

/// 从 1970 年起多少秒。
fn moment(p: &Piece<'_>) -> Option<i64> {
    let s = std::str::from_utf8(p.body).ok()?;
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (year, at) = match p.kind {
        0x17 => {
            let y = n(0..2)?;
            (if y < 50 { 2000 + y } else { 1900 + y }, 2)
        }
        0x18 => (n(0..4)?, 4),
        _ => return None,
    };
    let (month, day) = (n(at..at + 2)?, n(at + 2..at + 4)?);
    let (hour, minute) = (n(at + 4..at + 6)?, n(at + 6..at + 8)?);
    let second = n(at + 8..at + 10).unwrap_or(0);
    // 三月起算的年，闰日就在年末。
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let yoe = y.rem_euclid(400);
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

fn shown(t: i64) -> String {
    crate::mail::view::date(&crate::mail::utc(t))
}

fn colons(b: &[u8]) -> String {
    let b: Vec<String> = b.iter().map(|b| format!("{b:02X}")).collect();
    b.join(":")
}

/// 去掉为了表示正数补的零。
fn serial(b: &[u8]) -> String {
    let at = b.iter().position(|c| *c != 0).unwrap_or(b.len());
    colons(&b[at..])
}

fn algorithm(id: &str) -> &str {
    match id {
        "1.2.840.113549.1.1.1" => "RSA",
        "1.2.840.113549.1.1.4" => "MD5 + RSA",
        "1.2.840.113549.1.1.5" => "SHA-1 + RSA",
        "1.2.840.113549.1.1.10" => "RSASSA-PSS",
        "1.2.840.113549.1.1.11" => "SHA-256 + RSA",
        "1.2.840.113549.1.1.12" => "SHA-384 + RSA",
        "1.2.840.113549.1.1.13" => "SHA-512 + RSA",
        "1.2.840.10045.2.1" => "EC",
        "1.2.840.10045.4.1" => "SHA-1 + ECDSA",
        "1.2.840.10045.4.3.2" => "SHA-256 + ECDSA",
        "1.2.840.10045.4.3.3" => "SHA-384 + ECDSA",
        "1.2.840.10045.4.3.4" => "SHA-512 + ECDSA",
        "1.2.840.10040.4.1" => "DSA",
        "1.2.840.10040.4.3" => "SHA-1 + DSA",
        "1.2.840.10045.3.1.7" => "P-256",
        "1.3.132.0.34" => "P-384",
        "1.3.132.0.35" => "P-521",
        "1.3.132.0.10" => "secp256k1",
        "1.3.101.110" => "X25519",
        "1.3.101.112" => "Ed25519",
        "1.3.101.113" => "Ed448",
        "2.16.840.1.101.3.4.3.17" => "ML-DSA-44",
        "2.16.840.1.101.3.4.3.18" => "ML-DSA-65",
        "2.16.840.1.101.3.4.3.19" => "ML-DSA-87",
        // 国密。
        "1.2.156.10197.1.301" => "SM2",
        "1.2.156.10197.1.501" => "SM3 + SM2",
        n => n,
    }
}

/// 一段算法说明里的名字；椭圆曲线写明是哪一条。
fn method(b: &[u8]) -> String {
    let mut own = Parts(b);
    let Some(id) = own.next() else {
        return String::new();
    };
    let id = number(id.body);
    let mut s = algorithm(&id).to_owned();
    if let Some(p) = own.next().filter(|p| p.kind == 6) {
        let curve = number(p.body);
        let curve = algorithm(&curve);
        match s == "EC" {
            true if curve == "SM2" => s = curve.to_owned(),
            _ => {
                let _ = write!(s, " {curve}");
            }
        }
    }
    s
}

/// 公钥是哪一种、多少位。
fn public(b: &[u8]) -> Option<String> {
    let mut own = Parts(b);
    let mut s = method(own.next()?.body);
    let key = own.next().filter(|p| p.kind == 3)?;
    if s == "RSA"
        && let Some(all) = split(key.body.get(1..)?)
        && let Some(n) = all.first()
    {
        let at = n.body.iter().position(|c| *c != 0)?;
        let bits = (n.body.len() - at) * 8 - n.body[at].leading_zeros() as usize;
        let _ = write!(s, " {bits}");
    }
    Some(s)
}

/// 证书里附加的几项。
#[derive(Default)]
struct Extra {
    names: Vec<String>,
    uses: Vec<String>,
    root: Option<bool>,
}

fn extensions(b: &[u8]) -> Extra {
    let mut e = Extra::default();
    for one in split(b).unwrap_or_default() {
        let all: Vec<Piece<'_>> = Parts(one.body).collect();
        let (Some(id), Some(v)) = (all.first(), all.last().filter(|p| p.kind == 4)) else {
            continue;
        };
        match &*number(id.body) {
            "2.5.29.17" => {
                for n in split(v.body).unwrap_or_default() {
                    e.names.push(match n.kind {
                        0x81 | 0x82 | 0x86 => text(&n),
                        0x87 => match (<[u8; 4]>::try_from(n.body), <[u8; 16]>::try_from(n.body)) {
                            (Ok(a), _) => Ipv4Addr::from(a).to_string(),
                            (_, Ok(a)) => Ipv6Addr::from(a).to_string(),
                            _ => continue,
                        },
                        0xA4 => piece(n.body, 0)
                            .map(|p| name(p.body).whole)
                            .unwrap_or_default(),
                        _ => continue,
                    });
                }
            }
            "2.5.29.15" => {
                let Some(p) = piece(v.body, 0).filter(|p| p.kind == 3) else {
                    continue;
                };
                let bits = p.body.get(1).map_or(0, |b| u16::from(*b) << 8)
                    | p.body.get(2).map_or(0, |b| u16::from(*b));
                let all = [
                    t!("数字签名"),
                    t!("不可否认"),
                    t!("密钥加密"),
                    t!("数据加密"),
                    t!("密钥协商"),
                    t!("签发证书"),
                    t!("签发吊销列表"),
                ];
                let own = all
                    .iter()
                    .enumerate()
                    .filter(|a| bits & (0x8000 >> a.0) != 0);
                e.uses.extend(own.map(|a| (*a.1).to_owned()));
            }
            "2.5.29.37" => {
                for p in split(v.body).unwrap_or_default() {
                    let id = number(p.body);
                    e.uses.push(match &*id {
                        "1.3.6.1.5.5.7.3.1" => t!("服务器身份验证").to_owned(),
                        "1.3.6.1.5.5.7.3.2" => t!("客户端身份验证").to_owned(),
                        "1.3.6.1.5.5.7.3.3" => t!("代码签名").to_owned(),
                        "1.3.6.1.5.5.7.3.4" => t!("电子邮件保护").to_owned(),
                        "1.3.6.1.5.5.7.3.8" => t!("时间戳").to_owned(),
                        "2.5.29.37.0" => t!("所有用途").to_owned(),
                        _ => id,
                    });
                }
            }
            "2.5.29.19" => {
                let own = split(v.body).unwrap_or_default();
                let yes = own.first().filter(|p| p.kind == 1);
                e.root = Some(yes.is_some_and(|p| p.body.first().is_some_and(|b| *b != 0)));
            }
            _ => {}
        }
    }
    e
}

fn section(out: &mut String, kind: &str, title: &str) {
    let _ = write!(out, "<section><h2 dir=\"auto\">{}</h2>", escape(title));
    row(out, t!("类型"), &escape(kind));
}

/// 标题和要写的几行。
fn certificate(b: &[u8], now: i64, out: &mut String) -> Option<String> {
    let whole = split(b)?;
    let mut own = Parts(whole.first()?.body).peekable();
    own.next_if(|p| p.kind == 0xA0);
    let number = own.next().filter(|p| p.kind == 2)?;
    own.next()?;
    let from = name(own.next()?.body);
    let span: Vec<Piece<'_>> = Parts(own.next()?.body).collect();
    let to = name(own.next()?.body);
    let key = public(own.next()?.body)?;
    let extra = own.find(|p| p.kind == 0xA3);
    let extra = extra.map(|p| extensions(p.body)).unwrap_or_default();
    let title = match to.short.is_empty() {
        true => extra.names.first().cloned().unwrap_or_default(),
        false => to.short,
    };
    let kind = match extra.root {
        Some(true) => t!("证书颁发机构的证书"),
        _ => t!("证书"),
    };
    section(out, kind, &title);
    row(out, t!("颁发给"), &escape(&to.whole));
    row(out, t!("颁发者"), &escape(&from.whole));
    let (start, end) = (moment(span.first()?)?, moment(span.get(1)?)?);
    let mut valid = escape(&format!("{} – {}", shown(start), shown(end))).to_string();
    let state = match () {
        () if now > end => t!("已过期"),
        () if now < start => t!("尚未生效"),
        () => "",
    };
    if !state.is_empty() {
        let _ = write!(valid, " <em>{}</em>", escape(state));
    }
    row(out, t!("有效期"), &valid);
    row(out, t!("适用的名称"), &escape(&extra.names.join("\n")));
    row(out, t!("用途"), &escape(&ariadne_lang::list(&extra.uses)));
    row(out, t!("公钥"), &escape(&key));
    row(out, t!("签名算法"), &escape(&method(whole.get(1)?.body)));
    row(out, t!("序列号"), &serial(number.body));
    row(out, t!("SHA-1 指纹"), &colons(&sha1::Sha1::digest(b)));
    row(out, t!("SHA-256 指纹"), &colons(&sha2::Sha256::digest(b)));
    out.push_str("</section>");
    Some(title)
}

fn request(b: &[u8], out: &mut String) -> Option<String> {
    let whole = split(b)?;
    let mut own = Parts(whole.first()?.body);
    own.next().filter(|p| p.kind == 2)?;
    let to = name(own.next()?.body);
    let key = public(own.next()?.body)?;
    let mut extra = Extra::default();
    // 想要的附加项写在属性里。
    for a in own.filter(|p| p.kind == 0xA0) {
        for one in Parts(a.body) {
            let all: Vec<Piece<'_>> = Parts(one.body).collect();
            if let [id, v] = &all[..]
                && number(id.body) == "1.2.840.113549.1.9.14"
            {
                extra = extensions(v.body);
            }
        }
    }
    section(out, t!("证书请求"), &to.short);
    row(out, t!("申请者"), &escape(&to.whole));
    row(out, t!("适用的名称"), &escape(&extra.names.join("\n")));
    row(out, t!("用途"), &escape(&ariadne_lang::list(&extra.uses)));
    row(out, t!("公钥"), &escape(&key));
    row(out, t!("签名算法"), &escape(&method(whole.get(1)?.body)));
    out.push_str("</section>");
    Some(to.short)
}

fn revoked(b: &[u8], told: &mut Vec<String>, out: &mut String) -> Option<String> {
    let whole = split(b)?;
    let mut own = Parts(whole.first()?.body).peekable();
    own.next_if(|p| p.kind == 2);
    own.next()?;
    let from = name(own.next()?.body);
    let when = moment(&own.next()?)?;
    let next = own.next_if(|p| matches!(p.kind, 0x17 | 0x18));
    let list = own.next_if(|p| p.kind == 0x30);
    let list: Vec<Piece<'_>> = list.map(|l| Parts(l.body).collect()).unwrap_or_default();
    section(out, t!("证书吊销列表"), &from.short);
    row(out, t!("颁发者"), &escape(&from.whole));
    row(out, t!("本次更新"), &escape(&shown(when)));
    let next = next.and_then(|p| moment(&p)).map(shown);
    row(out, t!("下次更新"), &escape(&next.unwrap_or_default()));
    let count = ariadne_lang::grouped(list.len() as u64);
    row(out, t!("已吊销的证书"), &count);
    out.push_str("</section>");
    if !list.is_empty() {
        let _ = write!(
            out,
            "<table class=\"list\"><tr><th>{}</th><th>{}</th></tr>",
            escape(t!("序列号")),
            escape(t!("吊销时间"))
        );
        for one in list.iter().take(REVOKED) {
            let mut own = Parts(one.body);
            let (Some(n), Some(at)) = (own.next(), own.next()) else {
                continue;
            };
            let at = moment(&at).map(shown).unwrap_or_default();
            let _ = write!(
                out,
                "<tr><td>{}</td><td>{}</td></tr>",
                serial(n.body),
                escape(&at)
            );
        }
        out.push_str("</table>");
        if list.len() > REVOKED {
            told.push(tf!(
                "仅列出前 {n} 张证书，共 {all} 张",
                n = REVOKED,
                all = list.len()
            ));
        }
    }
    Some(from.short)
}

/// 一包证书（PKCS #7）里的每一张。
fn bundle(b: &[u8], out: &mut Vec<Thing>) -> Option<()> {
    let all = split(b)?;
    let [id, own, ..] = &all[..] else {
        return None;
    };
    if number(id.body) != "1.2.840.113549.1.7.2" {
        return None;
    }
    for p in Parts(piece(own.body, 0)?.body) {
        let make = match p.kind {
            0xA0 => Thing::Cert as fn(Vec<u8>) -> Thing,
            0xA1 => Thing::Revoked,
            _ => continue,
        };
        let mut rest = p.body;
        while let Some(one) = piece(rest, 0) {
            let long = rest.len() - one.rest.len();
            out.push(make(rest[..long].to_vec()));
            rest = one.rest;
        }
    }
    Some(())
}

/// 二进制的，是哪一种要看里面怎么排。
fn sort(b: &[u8], out: &mut Vec<Thing>) -> Option<()> {
    let one = piece(b, 0).filter(|p| p.kind == 0x30)?;
    // 后面多出来的不算进指纹。
    let own = &b[..b.len() - one.rest.len()];
    if bundle(own, out).is_some() {
        return Some(());
    }
    let mut parts = Parts(one.body);
    let (first, second) = (parts.next()?, parts.next()?);
    if first.kind == 0x30 && second.kind == 3 {
        public(one.body)?;
        out.push(Thing::Public(own.to_vec()));
        return Some(());
    }
    if first.kind == 2 {
        // 私钥，老的写法直接就是几个数。
        let many = Parts(one.body).count();
        let kind = if many >= 9 { "RSA" } else { "PKCS #8" };
        out.push(Thing::Private(kind.to_owned(), false));
        return Some(());
    }
    parts.next().filter(|p| p.kind == 3)?;
    let inner: Vec<u8> = Parts(first.body).map(|p| p.kind).collect();
    out.push(match &inner[..] {
        [0xA0, 2, 0x30, 0x30, 0x30, 0x30, 0x30, ..] | [2, 0x30, 0x30, 0x30, 0x30, 0x30, ..] => {
            Thing::Cert(own.to_vec())
        }
        [2, 0x30, 0x30, ..] if inner.get(3).is_none_or(|k| *k == 0xA0) => {
            Thing::Request(own.to_vec())
        }
        [2, 0x30, 0x30, 0x17 | 0x18, ..] | [0x30, 0x30, 0x17 | 0x18, ..] => {
            Thing::Revoked(own.to_vec())
        }
        _ => return None,
    });
    Some(())
}

/// 写成文字的：一段段 `-----BEGIN …-----`。
fn armoured(t: &str, out: &mut Vec<Thing>) {
    let mut lines = t.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let label = line.strip_prefix("-----BEGIN ");
        let Some(label) = label.and_then(|l| l.strip_suffix("-----")) else {
            continue;
        };
        let mut body = String::new();
        let mut locked = label.contains("ENCRYPTED");
        for line in lines.by_ref().take_while(|l| !l.starts_with("-----END")) {
            match line.contains(':') {
                true => locked |= line.contains("ENCRYPTED"),
                false => body.push_str(line),
            }
        }
        if out.len() >= MOST {
            return;
        }
        if let Some(kind) = label.strip_suffix("PRIVATE KEY") {
            let kind = kind.trim_end_matches("ENCRYPTED ").trim();
            let kind = if kind.is_empty() { "PKCS #8" } else { kind };
            out.push(Thing::Private(kind.to_owned(), locked));
            continue;
        }
        sort(&crate::mail::base64(body.as_bytes()), out);
    }
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let mut all = Vec::new();
    if b.first() == Some(&0x30) {
        sort(b, &mut all);
    } else {
        let text = crate::mail::plain_text(b);
        armoured(&text, &mut all);
        // 有的把二进制的直接写成一行行字，前后什么标记也没有。
        if all.is_empty() {
            sort(&crate::mail::base64(text.as_bytes()), &mut all);
        }
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_secs().cast_signed());
    let mut told = Vec::new();
    let (html, title) = page(&all, now, &mut told)?;
    let page = Page {
        html,
        titles: vec![(title, 0)],
        files: Vec::new(),
    };
    Some(print(source, &[page], told))
}

fn page(all: &[Thing], now: i64, told: &mut Vec<String>) -> Option<(String, String)> {
    let mut out = String::new();
    let mut title = None;
    let mut checked = true;
    for one in all {
        let own = match one {
            Thing::Cert(b) => {
                checked = false;
                certificate(b, now, &mut out)
            }
            Thing::Request(b) => request(b, &mut out),
            Thing::Revoked(b) => {
                checked = false;
                revoked(b, told, &mut out)
            }
            Thing::Public(b) => {
                let key = public(piece(b, 0)?.body)?;
                section(&mut out, t!("公钥"), t!("公钥"));
                row(&mut out, t!("算法"), &escape(&key));
                out.push_str("</section>");
                Some(t!("公钥").to_owned())
            }
            Thing::Private(kind, locked) => {
                section(&mut out, t!("私钥"), t!("私钥"));
                row(&mut out, t!("格式"), &escape(kind));
                row(
                    &mut out,
                    t!("加密"),
                    if *locked { t!("是") } else { t!("否") },
                );
                let hidden = t!("出于安全考虑，不显示私钥的内容");
                row(&mut out, t!("内容"), &linked(hidden));
                out.push_str("</section>");
                Some(t!("私钥").to_owned())
            }
        };
        title = title.or(own);
    }
    let title = title?;
    if !checked {
        told.push(t!("仅显示证书的内容，未验证其真伪和信任关系").to_owned());
    }
    let style = format!(
        "{STYLE}.list th:first-child{{width:auto}}\
         .list th:last-child{{width:160px}}.row>b{{min-width:112px}}"
    );
    let html = format!(
        "<!DOCTYPE html><html><body>{}</body></html>",
        apart(&out, &style)
    );
    Some((html, title))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn der(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        let mut b = vec![kind, 0x82];
        b.extend((body.len() as u16).to_be_bytes());
        b.extend(body);
        b
    }

    fn named(cn: &str) -> Vec<u8> {
        let one = der(0x30, &[&[6, 3, 0x55, 4, 3], &der(12, &[cn.as_bytes()])]);
        der(0x30, &[&der(0x31, &[&one])])
    }

    fn key() -> Vec<u8> {
        let rsa = [6, 9, 0x2A, 0x86, 0x48, 0x86, 0xF7, 13, 1, 1, 1];
        let mut n = vec![0x80; 129];
        n[0] = 0;
        let n = der(0x30, &[&der(2, &[&n]), &[2, 1, 3]]);
        der(0x30, &[&der(0x30, &[&rsa, &[5, 0]]), &der(3, &[&[0], &n])])
    }

    fn sample() -> Vec<u8> {
        let how = [6, 9, 0x2A, 0x86, 0x48, 0x86, 0xF7, 13, 1, 1, 11];
        let how = der(0x30, &[&how, &[5, 0]]);
        let span = der(
            0x30,
            &[b"\x17\x0D200101000000Z", b"\x18\x0F20500101000000Z"],
        );
        let names = der(
            0x30,
            &[&der(0x82, &[b"a.example"]), &[0x87, 4, 10, 0, 0, 1]],
        );
        let names = der(0x30, &[&[6, 3, 0x55, 0x1D, 17], &der(4, &[&names])]);
        let uses = der(
            0x30,
            &[
                &[6, 3, 0x55, 0x1D, 15, 1, 1, 255],
                &der(4, &[&[3, 2, 5, 0xA0]]),
            ],
        );
        let own = der(
            0x30,
            &[
                &[0xA0, 3, 2, 1, 2],
                &[2, 3, 0, 0xAB, 0xCD],
                &how,
                &named("Root"),
                &span,
                &named("Site <1>"),
                &key(),
                &der(0xA3, &[&der(0x30, &[&names, &uses])]),
            ],
        );
        der(0x30, &[&own, &how, &[3, 2, 0, 1]])
    }

    #[test]
    fn a_certificate() {
        let mut all = Vec::new();
        sort(&sample(), &mut all).unwrap();
        let mut told = Vec::new();
        let (html, title) = page(&all, 1_700_000_000, &mut told).unwrap();
        assert_eq!((title.as_str(), told.len()), ("Site <1>", 1));
        for s in [
            "Site &lt;1&gt;",
            "CN=Root",
            "RSA 1024",
            "AB:CD",
            "a.example\n10.0.0.1",
            "SHA-256 + RSA",
        ] {
            assert!(html.contains(s), "{s}: {html}");
        }
        assert!(!html.contains(t!("已过期")));
        let late = page(&all, 9_000_000_000, &mut told).unwrap().0;
        assert!(late.contains(t!("已过期")));
        // 写成文字的，和私钥放在一起。
        use base64::Engine as _;
        let b = base64::engine::general_purpose::STANDARD.encode(sample());
        let t = format!(
            "x\n-----BEGIN CERTIFICATE-----\r\n{b}\r\n-----END CERTIFICATE-----\n-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n\nSECRET\n-----END RSA PRIVATE KEY-----\n"
        );
        let mut all = Vec::new();
        armoured(&t, &mut all);
        assert!(matches!(&all[..], [Thing::Cert(_), Thing::Private(k, true)] if k == "RSA"));
        assert!(!page(&all, 0, &mut told).unwrap().0.contains("SECRET"));
        // 一包里的一张。
        let own = der(
            0x30,
            &[
                &[2, 1, 1],
                &[0x31, 0],
                &[0x30, 0],
                &der(0xA0, &[&sample()]),
                &[0x31, 0],
            ],
        );
        let signed = [6, 9, 0x2A, 0x86, 0x48, 0x86, 0xF7, 13, 1, 7, 2];
        let mut all = Vec::new();
        sort(&der(0x30, &[&signed, &der(0xA0, &[&own])]), &mut all).unwrap();
        assert!(matches!(&all[..], [Thing::Cert(_)]));
        let d = sample();
        for i in 0..d.len() {
            let mut d = d.clone();
            d[i] ^= 0x55;
            let mut all = Vec::new();
            sort(&d, &mut all);
            page(&all, 0, &mut Vec::new());
        }
    }

    #[test]
    fn dates_and_numbers() {
        let at = |s: &str| moment(&piece(&der(0x18, &[s.as_bytes()]), 0).unwrap());
        assert_eq!(at("19700101000000Z"), Some(0));
        assert_eq!(at("20240229120000Z"), Some(1_709_208_000));
        assert_eq!(
            number(&[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D]),
            "1.2.840.113549"
        );
        assert_eq!(number(&[0x55, 0x1D, 0x11]), "2.5.29.17");
    }
}
