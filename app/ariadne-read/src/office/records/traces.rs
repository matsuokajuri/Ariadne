//! 抓包文件（pcap、pcapng，和微软网络监视器的 `.cap`）：一个数据包一行，和 Wireshark 的列表一样，写明从哪儿到哪儿、是什么
//! 协议、说了什么。翻到哪儿解到哪儿。

use std::fmt::Write as _;
use std::io::Read as _;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::Range;
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_gis::arrow::timestamp_text;

use super::{Datum, Made, Records, extent};
use crate::office::{format::days, review::local};

/// 世界时间写成这里的时间；`per` 是一秒分几份。
pub(super) fn stamp(v: i64, per: u32) -> String {
    let s = timestamp_text(v, per);
    let Some((head, tail)) = s.split_at_checked(16) else {
        return s;
    };
    // 时区差的是整分钟，秒和后面的不变。
    format!("{}{tail}", local(head)).replacen('T', " ", 1)
}

pub fn is_capture(b: &[u8]) -> bool {
    matches!(
        b.first_chunk(),
        Some(
            [0xA1, 0xB2, 0xC3, 0xD4 | 0xCD]
                | [0xD4, 0xC3, 0xB2, 0xA1]
                | [0xA1, 0xB2, 0x3C, 0x4D]
                | [0x4D, 0x3C, 0xB2, 0xA1]
                | [0x0A, 0x0D, 0x0D, 0x0A]
        )
    ) || is_monitor(b)
}

/// 微软网络监视器：第一版和第二版。
fn is_monitor(b: &[u8]) -> bool {
    b.starts_with(b"RTSS") || b.starts_with(b"GMBU")
}

/// 抓包文件常常压成 `.pcap.gz` 存着，抓包软件都直接打开。
pub fn unpacked(source: &Source) -> Option<Arc<Source>> {
    let b = source.bytes();
    let open = || flate2::read::MultiGzDecoder::new(b);
    let mut head = [0; 4];
    open().read_exact(&mut head).ok()?;
    if !b.starts_with(&[0x1F, 0x8B]) || !is_capture(&head) {
        return None;
    }
    let mut all = Vec::new();
    // 断在半路的，前面解出来的照用。
    let _ = open().take(1 << 30).read_to_end(&mut all);
    let name = source.path().with_extension("");
    Some(Arc::new(Source::from_vec(name, all)))
}

/// 一个包：数据从哪儿到哪儿、什么时候、哪种网络、原来多长。
struct Spot {
    at: usize,
    long: u32,
    whole: u32,
    time: i64,
    per: u32,
    link: u16,
}

struct Capture {
    source: Arc<Source>,
    heads: Vec<String>,
    all: Vec<Spot>,
    /// 时间写的就是抓的地方的钟点。
    clock: bool,
}

struct Words<'a> {
    b: &'a [u8],
    big: bool,
}

impl Words<'_> {
    fn u32(&self, at: usize) -> Option<u32> {
        let b = *self.b.get(at..)?.first_chunk()?;
        Some(match self.big {
            true => u32::from_be_bytes(b),
            false => u32::from_le_bytes(b),
        })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b = *self.b.get(at..)?.first_chunk()?;
        Some(match self.big {
            true => u16::from_be_bytes(b),
            false => u16::from_le_bytes(b),
        })
    }
}

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let b = source.bytes();
    let clock = is_monitor(b);
    let (all, torn) = match b.starts_with(&[0x0A, 0x0D, 0x0D, 0x0A]) {
        _ if clock => monitor(b),
        true => next_generation(b),
        false => plain(b),
    };
    if all.is_empty() && torn {
        return Err(crate::broken());
    }
    let heads = [
        t!("序号"),
        t!("时间"),
        t!("源地址"),
        t!("目标地址"),
        t!("协议"),
        t!("长度"),
        t!("内容"),
    ];
    let own = Capture {
        source: Arc::clone(source),
        heads: heads.map(str::to_owned).to_vec(),
        all,
        clock,
    };
    let what = extent(
        if clock { "NetMon" } else { "PCAP" },
        own.all.len(),
        own.heads.len(),
    );
    let torn = torn
        .then(|| crate::ended().to_owned())
        .into_iter()
        .collect();
    Ok((what, vec![(stem, Box::new(own) as Box<dyn Records>)], torn))
}

fn plain(b: &[u8]) -> (Vec<Spot>, bool) {
    let w = Words {
        b,
        big: b[0] == 0xA1,
    };
    let per = match b.contains(&0x3C) && matches!(b[..4], [_, 0x3C, ..] | [_, _, 0x3C, _]) {
        true => 1_000_000_000,
        false => 1_000_000,
    };
    let link = w.u32(20).unwrap_or(1) as u16;
    let mut at = 24;
    let mut all = Vec::new();
    while at < b.len() {
        let head = || Some([w.u32(at)?, w.u32(at + 4)?, w.u32(at + 8)?, w.u32(at + 12)?]);
        let Some([sec, sub, long, whole]) = head() else {
            return (all, true);
        };
        at += 16;
        if b.len() - at < long as usize {
            return (all, true);
        }
        let time = i64::from(sec) * i64::from(per) + i64::from(sub);
        all.push(Spot {
            at,
            long,
            whole,
            time,
            per,
            link,
        });
        at += long as usize;
    }
    (all, false)
}

/// 网络监视器的：开头写着从什么时候起，最后一张表写着每个包在哪儿。
fn monitor(b: &[u8]) -> (Vec<Spot>, bool) {
    let w = Words { b, big: false };
    let half = |at: usize| w.u16(at).unwrap_or(0);
    let second = b[0] == b'G';
    let minor = b.get(4).copied().unwrap_or(0);
    let day = days(half(8).into(), half(10).into(), half(14).into());
    let clock = [16, 18, 20]
        .iter()
        .fold(0, |n, at| n * 60 + i64::from(half(*at)));
    let start = (day * 86_400 + clock) * 1_000_000 + i64::from(half(22)) * 1000;
    let (table, long) = (
        w.u32(24).unwrap_or(0) as usize,
        w.u32(28).unwrap_or(0) as usize,
    );
    let mut all = Vec::new();
    for i in 0..long / 4 {
        let spot = || {
            let from = w.u32(table.checked_add(4 * i)?)? as usize;
            // 第一版用毫秒，长度也只有一半。
            let (time, whole, long, at) = match second {
                true => {
                    let high = i64::from(w.u32(from.checked_add(4)?)?) << 32;
                    let time = high | i64::from(w.u32(from)?);
                    (time, w.u32(from + 8)?, w.u32(from + 12)?, from + 16)
                }
                false => {
                    let time = i64::from(w.u32(from)?) * 1000;
                    let own = |at| w.u16(at).map(u32::from);
                    (time, own(from.checked_add(4)?)?, own(from + 6)?, from + 8)
                }
            };
            let end = at.checked_add(long as usize).filter(|e| *e <= b.len())?;
            // 后来每个包后面各写各的网络。
            let own = (second && minor >= 1).then(|| w.u16(end)).flatten();
            let link = match own.unwrap_or(half(6)) {
                1 => 1,
                2 => 6,
                3 => 10,
                6 => 105,
                7..=9 => 101,
                n if n & 0xF000 == 0xE000 => n & 0x0FFF,
                n => n | 0x8000,
            };
            Some(Spot {
                at,
                long,
                whole,
                time: start.saturating_add(time),
                per: 1_000_000,
                link,
            })
        };
        match spot() {
            Some(s) => all.push(s),
            None => return (all, true),
        }
    }
    (all, false)
}

fn next_generation(b: &[u8]) -> (Vec<Spot>, bool) {
    let mut w = Words { b, big: false };
    let mut all = Vec::new();
    // 每块网卡：哪种网络、一秒分几份。
    let mut cards: Vec<(u16, u32)> = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let Some(kind) = w.u32(at) else {
            return (all, true);
        };
        if kind == 0x0A0D_0D0A {
            w.big = b.get(at + 8) == Some(&0x1A);
            cards.clear();
        }
        let Some(long) = w.u32(at + 4).map(|n| n as usize) else {
            return (all, true);
        };
        if long < 12 || long > b.len() - at {
            return (all, true);
        }
        let end = at + long - 4;
        match kind {
            1 => cards.push(card(&w, at + 8, end)),
            3 | 6 => {
                let spot = || {
                    let (which, time, from) = match kind {
                        6 => {
                            let time = u64::from(w.u32(at + 12)?) << 32;
                            (w.u32(at + 8)?, time | u64::from(w.u32(at + 16)?), at + 20)
                        }
                        _ => (0, 0, at + 8),
                    };
                    let (link, per) = *cards.get(which as usize)?;
                    let (long, whole, at) = match kind {
                        6 => (w.u32(from)?, w.u32(from + 4)?, from + 8),
                        _ => {
                            let n = w.u32(from)?;
                            (n.min((end - from - 4) as u32), n, from + 4)
                        }
                    };
                    let fits = at + long as usize <= end;
                    fits.then_some(Spot {
                        at,
                        long,
                        whole,
                        time: time.cast_signed(),
                        per,
                        link,
                    })
                };
                all.extend(spot());
            }
            _ => {}
        }
        at += long.next_multiple_of(4);
    }
    (all, false)
}

fn card(w: &Words<'_>, at: usize, end: usize) -> (u16, u32) {
    let link = w.u16(at).unwrap_or(1);
    let mut per = 1_000_000;
    let mut at = at + 8;
    while let (Some(code), Some(n)) = (w.u16(at), w.u16(at + 2))
        && at < end
        && code != 0
    {
        if code == 9
            && let Some(v) = w.b.get(at + 4)
        {
            // 十的几次方；最高位为一的是二的几次方。
            per = match v & 0x80 {
                0 => 10u32.checked_pow(u32::from(*v)),
                _ => 2u32.checked_pow(u32::from(v & 0x7F)),
            }
            .unwrap_or(1_000_000_000);
        }
        at += 4 + usize::from(n).next_multiple_of(4);
    }
    (link, per)
}

impl Records for Capture {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.all.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let one = |(i, s): (usize, &Spot)| {
            let b = &self.source.bytes()[s.at..s.at + s.long as usize];
            let p = Packet::read(s.link, b);
            let time = match (s.time, s.per.is_power_of_two()) {
                (0, _) => String::new(),
                // 二进制的小数换成微秒。
                (v, true) => {
                    let (v, per) = (i128::from(v), i128::from(s.per));
                    stamp((v * 1_000_000 / per) as i64, 1_000_000)
                }
                (v, _) if self.clock => timestamp_text(v, s.per).replacen('T', " ", 1),
                (v, _) => stamp(v, s.per),
            };
            let all = [
                Datum::int(i as u64 + 1),
                Datum::text(time),
                Datum::text(p.from),
                Datum::text(p.to),
                Datum::text(p.kind),
                Datum::int(s.whole),
                Datum::text(p.says),
            ];
            let all = all.into_iter().enumerate();
            all.filter(|(c, _)| cols.contains(c)).map(|d| d.1).collect()
        };
        let all = self.all.iter().enumerate().skip(from).take(n);
        all.map(one).collect()
    }
}

#[derive(Default)]
struct Packet {
    from: String,
    to: String,
    kind: String,
    says: String,
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

fn hardware(b: &[u8]) -> String {
    let b: Vec<String> = b.iter().map(|b| format!("{b:02x}")).collect();
    b.join(":")
}

fn four(b: &[u8]) -> Option<Ipv4Addr> {
    Some(Ipv4Addr::from(*b.first_chunk::<4>()?))
}

fn six(b: &[u8]) -> Option<Ipv6Addr> {
    Some(Ipv6Addr::from(*b.first_chunk::<16>()?))
}

impl Packet {
    fn read(link: u16, b: &[u8]) -> Packet {
        let mut p = Packet::default();
        // 截短了的，读到哪儿算哪儿。
        let _ = match link {
            1 => p.ethernet(b),
            12 | 14 | 101 | 228 | 229 => p.internet(b),
            0 | 108 => b.get(4..).and_then(|b| p.internet(b)),
            113 => be16(b, 14).and_then(|k| p.inner(k, b.get(16..)?)),
            276 => be16(b, 0).and_then(|k| p.inner(k, b.get(20..)?)),
            9 | 50 => p.dialled(b),
            252 => p.layer(b),
            // 网络监视器自己记的：系统的事件、网卡的说明。
            0x8000.. => {
                p.kind = if link == 0xFFE0 { "ETW" } else { "NetMon" }.into();
                Some(())
            }
            n => {
                p.kind = match n {
                    6 => "Token Ring".into(),
                    10 => "FDDI".into(),
                    104 => "HDLC".into(),
                    105 | 119 | 127 | 163 | 192 => "802.11".into(),
                    107 => "Frame Relay".into(),
                    187 | 201 => "Bluetooth".into(),
                    189 | 220 | 249 | 266 | 288 | 293..=295 => "USB".into(),
                    195 | 215 | 230 | 283 => "802.15.4".into(),
                    227 => "CAN".into(),
                    251 | 256 => "Bluetooth LE".into(),
                    253 => "Netlink".into(),
                    n => format!("LINKTYPE {n}"),
                };
                Some(())
            }
        };
        p
    }

    /// 拨号上网的：前面可能多两个字节。
    fn dialled(&mut self, b: &[u8]) -> Option<()> {
        self.kind = "PPP".into();
        let b = b.strip_prefix(&[0xFF, 3]).unwrap_or(b);
        match be16(b, 0)? {
            0x21 | 0x57 => self.internet(b.get(2..)?),
            _ => Some(()),
        }
    }

    /// 从别的包里取出来的一层：先是几条说明，写着用什么协议、从哪儿到哪儿。
    fn layer(&mut self, b: &[u8]) -> Option<()> {
        self.kind = "PDU".into();
        let (mut at, mut ports) = (0, [None; 2]);
        loop {
            let (what, long) = (be16(b, at)?, usize::from(be16(b, at + 2)?));
            let own = b.get(at + 4..at + 4 + long)?;
            at += 4 + long;
            let text = || {
                let s = String::from_utf8_lossy(own);
                s.trim_end_matches('\0').to_owned()
            };
            match what {
                0 => break,
                12..=14 | 33 => self.kind = text().to_uppercase(),
                20 => self.from = four(own)?.to_string(),
                21 => self.to = four(own)?.to_string(),
                22 => self.from = six(own)?.to_string(),
                23 => self.to = six(own)?.to_string(),
                25 | 26 => {
                    let port = own.first_chunk().map(|p| u32::from_be_bytes(*p));
                    ports[usize::from(what - 25)] = port;
                }
                36 => self.says = text(),
                _ => {}
            }
        }
        if let ([Some(from), Some(to)], true) = (ports, self.says.is_empty()) {
            self.says = format!("{from} → {to} Len={}", b.len() - at);
        }
        Some(())
    }

    fn ethernet(&mut self, b: &[u8]) -> Option<()> {
        self.to = hardware(b.get(..6)?);
        self.from = hardware(b.get(6..12)?);
        self.inner(be16(b, 12)?, b.get(14..)?)
    }

    fn inner(&mut self, kind: u16, b: &[u8]) -> Option<()> {
        match kind {
            0x0800 | 0x86DD => self.internet(b)?,
            0x8100 | 0x88A8 | 0x9100 => self.inner(be16(b, 2)?, b.get(4..)?)?,
            0x8864 => match be16(b, 6)? {
                0x21 | 0x57 => self.internet(b.get(8..)?)?,
                _ => self.kind = "PPPoE".into(),
            },
            0x8863 => self.kind = "PPPoED".into(),
            0x0806 => {
                self.kind = "ARP".into();
                let (from, to) = (four(b.get(14..)?)?, four(b.get(24..)?)?);
                self.says = match be16(b, 6)? {
                    1 => format!("Who has {to}? Tell {from}"),
                    _ => format!("{from} is at {}", hardware(b.get(8..14)?)),
                };
            }
            0x88CC => self.kind = "LLDP".into(),
            0x888E => self.kind = "EAPOL".into(),
            n if n < 0x600 => self.kind = "LLC".into(),
            n => self.kind = format!("0x{n:04x}"),
        }
        Some(())
    }

    fn internet(&mut self, b: &[u8]) -> Option<()> {
        let (mut kind, mut rest);
        if b.first()? >> 4 == 6 {
            self.kind = "IPv6".into();
            self.from = six(b.get(8..)?)?.to_string();
            self.to = six(b.get(24..)?)?.to_string();
            (kind, rest) = (b[6], &b[40..]);
            // 夹在中间的几种附加的头。
            while matches!(kind, 0 | 43 | 44 | 60) {
                let n = match kind {
                    44 => 8,
                    _ => usize::from(*rest.get(1)?) * 8 + 8,
                };
                (kind, rest) = (*rest.first()?, rest.get(n..)?);
            }
        } else {
            self.kind = "IPv4".into();
            self.from = four(b.get(12..)?)?.to_string();
            self.to = four(b.get(16..)?)?.to_string();
            let head = usize::from(b[0] & 15) * 4;
            // 后面凑数的字节不算。
            let long = usize::from(be16(b, 2)?);
            let long = if long < head {
                b.len()
            } else {
                long.min(b.len())
            };
            (kind, rest) = (b[9], b.get(head..long)?);
            let piece = be16(b, 6)?;
            if piece & 0x1FFF != 0 {
                let at = usize::from(piece & 0x1FFF) * 8;
                self.says = format!("Fragment, offset {at}");
                return Some(());
            }
        }
        self.carried(kind, rest)
    }

    fn carried(&mut self, kind: u8, b: &[u8]) -> Option<()> {
        match kind {
            1 | 58 => {
                self.kind = if kind == 1 { "ICMP" } else { "ICMPv6" }.into();
                let what = match (kind, *b.first()?) {
                    (1, 8) | (58, 128) => "Echo request",
                    (1, 0) | (58, 129) => "Echo reply",
                    (1, 3) | (58, 1) => "Destination unreachable",
                    (1, 11) | (58, 3) => "Time exceeded",
                    (58, 2) => "Packet too big",
                    (58, 133) => "Router solicitation",
                    (58, 134) => "Router advertisement",
                    (58, 135) => "Neighbor solicitation",
                    (58, 136) => "Neighbor advertisement",
                    (_, n) => {
                        self.says = format!("Type {n}");
                        return Some(());
                    }
                };
                self.says = what.into();
            }
            2 => self.kind = "IGMP".into(),
            6 => self.stream(b)?,
            17 => self.datagram(b)?,
            47 => self.kind = "GRE".into(),
            50 => self.kind = "ESP".into(),
            89 => self.kind = "OSPF".into(),
            132 => self.kind = "SCTP".into(),
            n => self.says = format!("Protocol {n}"),
        }
        Some(())
    }

    fn stream(&mut self, b: &[u8]) -> Option<()> {
        self.kind = "TCP".into();
        let (from, to) = (be16(b, 0)?, be16(b, 2)?);
        let flags = *b.get(13)?;
        let body = b.get(usize::from(b[12] >> 4) * 4..)?;
        let names = ["FIN", "SYN", "RST", "PSH", "ACK", "URG"];
        let own = names.iter().enumerate().filter(|n| flags >> n.0 & 1 != 0);
        let own: Vec<&str> = own.map(|n| *n.1).collect();
        self.says = format!("{from} → {to} [{}] Len={}", own.join(", "), body.len());
        if let [20..=23, 3, _, ..] = body {
            self.kind = "TLS".into();
            let what = match (body[0], body.get(5)) {
                (20, _) => "Change cipher spec",
                (21, _) => "Alert",
                (22, Some(1)) => "Client hello",
                (22, Some(2)) => "Server hello",
                (22, _) => "Handshake",
                _ => "Application data",
            };
            self.says = what.into();
            if what == "Client hello"
                && let Some(name) = server_name(body.get(5..)?)
            {
                let _ = write!(self.says, " (SNI={name})");
            }
        } else if let Some(line) = first_line(body) {
            self.kind = "HTTP".into();
            self.says = line;
        } else if from == 53 || to == 53 {
            self.names("DNS", body.get(2..)?)?;
        } else if body.starts_with(b"SSH-") {
            self.kind = "SSH".into();
            self.says = printable(body);
        }
        Some(())
    }

    fn datagram(&mut self, b: &[u8]) -> Option<()> {
        self.kind = "UDP".into();
        let (from, to) = (be16(b, 0)?, be16(b, 2)?);
        let body = b.get(8..)?;
        self.says = format!("{from} → {to} Len={}", body.len());
        let has = |n: u16| from == n || to == n;
        if has(53) || has(5353) || has(5355) {
            let kind = match (has(5353), has(5355)) {
                (true, _) => "MDNS",
                (_, true) => "LLMNR",
                _ => "DNS",
            };
            self.names(kind, body)?;
        } else if has(67) || has(68) {
            self.kind = "DHCP".into();
        } else if has(123) {
            self.kind = "NTP".into();
        } else if has(1900) {
            self.kind = "SSDP".into();
            self.says = printable(body);
        } else if has(443) {
            self.kind = "QUIC".into();
        }
        Some(())
    }

    /// 问的是哪个名字，答的是哪几个地址。
    fn names(&mut self, kind: &str, b: &[u8]) -> Option<()> {
        self.kind = kind.into();
        let (flags, asked, told) = (be16(b, 2)?, be16(b, 4)?, be16(b, 6)?);
        let reply = flags & 0x8000 != 0;
        let mut s = if reply { "Response" } else { "Query" }.to_owned();
        let mut at = 12;
        let mut last = String::new();
        for _ in 0..asked.min(8) {
            let name = domain(b, &mut at)?;
            let _ = write!(s, " {} {name}", record_kind(be16(b, at)?));
            last = name;
            at += 4;
        }
        for _ in 0..told.min(16) {
            let name = domain(b, &mut at)?;
            let (kind, n) = (be16(b, at)?, usize::from(be16(b, at + 8)?));
            at += 10;
            let data = b.get(at..at + n)?;
            if name != last && kind != 5 {
                last.clone_from(&name);
            }
            let _ = match kind {
                1 => write!(s, " A {}", four(data)?),
                28 => write!(s, " AAAA {}", six(data)?),
                5 | 12 | 2 => {
                    let to = domain(b, &mut at.clone())?;
                    write!(s, " {} {to}", record_kind(kind))
                }
                n => write!(s, " {}", record_kind(n)),
            };
            at += n;
        }
        if flags & 15 == 3 {
            s.push_str(" No such name");
        }
        self.says = s;
        Some(())
    }
}

fn record_kind(n: u16) -> String {
    let own = match n {
        1 => "A",
        2 => "NS",
        5 => "CNAME",
        6 => "SOA",
        12 => "PTR",
        15 => "MX",
        16 => "TXT",
        28 => "AAAA",
        33 => "SRV",
        41 => "OPT",
        47 => "NSEC",
        64 => "SVCB",
        65 => "HTTPS",
        255 => "ANY",
        n => return format!("TYPE{n}"),
    };
    own.to_owned()
}

/// 一段一段写的域名；后半截可能写着“和前面哪儿一样”。
fn domain(b: &[u8], at: &mut usize) -> Option<String> {
    let mut s = String::new();
    let mut i = *at;
    let mut jumped = false;
    for _ in 0..128 {
        let n = usize::from(*b.get(i)?);
        if n & 0xC0 == 0xC0 {
            if !jumped {
                *at = i + 2;
            }
            jumped = true;
            i = usize::from(be16(b, i)? & 0x3FFF);
            continue;
        }
        i += 1;
        if n == 0 {
            if !jumped {
                *at = i;
            }
            return Some(if s.is_empty() { "<Root>".into() } else { s });
        }
        if !s.is_empty() {
            s.push('.');
        }
        s.push_str(&String::from_utf8_lossy(b.get(i..i + n)?));
        i += n;
    }
    None
}

/// 打招呼的那一句里写着要找的网站。
fn server_name(b: &[u8]) -> Option<String> {
    let mut at = 4 + 2 + 32;
    at += 1 + usize::from(*b.get(at)?);
    at += 2 + usize::from(be16(b, at)?);
    at += 1 + usize::from(*b.get(at)?);
    at += 2;
    loop {
        let (kind, n) = (be16(b, at)?, usize::from(be16(b, at + 2)?));
        at += 4;
        if kind == 0 {
            let n = usize::from(be16(b, at + 3)?);
            let name = b.get(at + 5..at + 5 + n)?;
            return Some(String::from_utf8_lossy(name).into_owned());
        }
        at += n;
    }
}

fn printable(b: &[u8]) -> String {
    let line = b.split(|c| matches!(c, b'\r' | b'\n')).next();
    let line = &line.unwrap_or_default();
    String::from_utf8_lossy(&line[..line.len().min(300)]).into_owned()
}

fn first_line(b: &[u8]) -> Option<String> {
    const STARTS: [&[u8]; 9] = [
        b"GET ",
        b"POST ",
        b"PUT ",
        b"HEAD ",
        b"DELETE ",
        b"OPTIONS ",
        b"PATCH ",
        b"CONNECT ",
        b"HTTP/1.",
    ];
    STARTS
        .iter()
        .any(|s| b.starts_with(s))
        .then(|| printable(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(m: Made) -> Vec<Vec<String>> {
        let (_, list, _) = m.unwrap();
        let all = list[0].1.read(0, 100, 0..7, false);
        let one = |r: Vec<Datum>| r.into_iter().map(|d| d.text).collect();
        all.into_iter().map(one).collect()
    }

    fn ip(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut b = vec![
            0x45,
            0,
            0,
            20 + body.len() as u8,
            0,
            0,
            0,
            0,
            64,
            kind,
            0,
            0,
        ];
        b.extend([192, 168, 1, 2, 9, 9, 9, 9]);
        b.extend(body);
        b
    }

    #[test]
    fn packets_of_both_kinds() {
        let mut dns = vec![0xD4, 0x31, 0, 53, 0, 0, 0, 0];
        dns.extend([0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        dns.extend(b"\x07example\x03com\0\0\x01\0\x01");
        let frame = [&[1; 6], &[2; 6], &[8, 0][..], &ip(17, &dns), &[0; 3]].concat();
        let mut b = 0xA1B2_C3D4_u32.to_le_bytes().to_vec();
        b.extend([2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0]);
        for n in [1_600_000_000, 250_000, frame.len() as u32, 99] {
            b.extend(n.to_le_bytes());
        }
        b.extend(&frame);
        let read = |b: &[u8]| {
            open(
                &Arc::new(Source::from_vec("a.pcap", b.to_vec())),
                "a".into(),
            )
        };
        let own = show(read(&b));
        assert_eq!(own[0][0], "1");
        assert!(own[0][1].ends_with(":40.25"), "{own:?}");
        assert_eq!(
            own[0][2..],
            ["192.168.1.2", "9.9.9.9", "DNS", "99", "Query A example.com"]
        );
        assert_eq!(read(&b[..b.len() - 1]).err().map(|_| ()), Some(()));
        // 新的写法，大端的，只有一个 TCP 包，直接是 IP。
        let mut hello = vec![22, 3, 1, 0, 60, 1, 0, 0, 56, 3, 3];
        hello.extend([7; 32]);
        hello.extend([0, 0, 2, 0x13, 1, 1, 0, 0, 13, 0, 0, 0, 9, 0, 7, 0, 0, 4]);
        hello.extend(b"a.cn");
        let mut tcp = vec![0xC0, 0, 1, 187, 0, 0, 0, 0, 0, 0, 0, 0, 0x50, 0x18];
        tcp.extend([0; 6]);
        tcp.extend(hello);
        let packet = ip(6, &tcp);
        let block = |kind: u32, body: &[u8]| {
            let long = (12 + body.len().next_multiple_of(4)) as u32;
            let mut b = [kind.to_be_bytes(), long.to_be_bytes()].concat();
            b.extend(body);
            b.resize(long as usize - 4, 0);
            b.extend(long.to_be_bytes());
            b
        };
        let mut b = block(0x0A0D_0D0A, &[0x1A, 0x2B, 0x3C, 0x4D, 0, 1, 0, 0]);
        b.extend(block(
            1,
            &[0, 101, 0, 0, 0, 0, 0, 0, 0, 9, 0, 1, 3, 0, 0, 0],
        ));
        let time = 1_600_000_000_500u64;
        let long = packet.len() as u32;
        let mut body = vec![0; 4];
        body.extend(time.to_be_bytes());
        body.extend([long.to_be_bytes(), long.to_be_bytes()].concat());
        body.extend(&packet);
        b.extend(block(6, &body));
        let own = show(read(&b));
        assert!(own[0][1].ends_with(":40.5"), "{own:?}");
        assert_eq!(
            (&*own[0][4], &*own[0][6]),
            ("TLS", "Client hello (SNI=a.cn)")
        );
        for n in 28..b.len() {
            drop(read(&b[..n]));
        }
    }

    #[test]
    fn layers_taken_out_of_packets() {
        let mut b = vec![0, 12, 0, 8];
        b.extend(b"rdpdr\0\0\0");
        b.extend([0, 20, 0, 4, 192, 0, 2, 2, 0, 21, 0, 4, 192, 0, 2, 1]);
        b.extend([0, 25, 0, 4, 0, 0, 13, 61, 0, 26, 0, 4, 0, 0, 195, 80]);
        b.extend([0, 0, 0, 0, 1, 2, 3]);
        let p = Packet::read(252, &b);
        assert_eq!(
            [p.from, p.to, p.kind, p.says],
            ["192.0.2.2", "192.0.2.1", "RDPDR", "3389 → 50000 Len=3"]
        );
        for n in 0..b.len() {
            Packet::read(252, &b[..n]);
        }
        let b = [&[0xFF, 3, 0, 0x21][..], &ip(17, &[0, 9, 0, 9, 0, 0, 0, 0])].concat();
        assert_eq!(Packet::read(9, &b).says, "9 → 9 Len=0");
    }

    #[test]
    fn captures_of_the_network_monitor() {
        let packet = ip(17, &[0, 53, 0, 53, 0, 0, 0, 0]);
        let made = |second: bool| {
            let mut b = if second {
                *b"GMBU\x01\x02"
            } else {
                *b"RTSS\x01\x01"
            }
            .to_vec();
            b.extend(
                [9u16, 2020, 9, 0, 13, 20, 26, 40, 250]
                    .map(u16::to_le_bytes)
                    .concat(),
            );
            let long = packet.len() as u32;
            let table = 128 + 2 * (long + if second { 18 } else { 8 });
            b.extend([table.to_le_bytes(), 8u32.to_le_bytes()].concat());
            b.resize(128, 0);
            let mut at = Vec::new();
            for (time, link) in [(0u64, 9u16), (2_000_000, 0xFFE0)] {
                at.extend((b.len() as u32).to_le_bytes());
                if second {
                    b.extend(time.to_le_bytes());
                    b.extend([99u32.to_le_bytes(), long.to_le_bytes()].concat());
                } else {
                    b.extend((time as u32 / 1000).to_le_bytes());
                    b.extend([99u16.to_le_bytes(), (long as u16).to_le_bytes()].concat());
                }
                b.extend(&packet);
                if second {
                    b.extend(link.to_le_bytes());
                }
            }
            b.extend(at);
            b
        };
        let read = |b: &[u8]| {
            let source = Arc::new(Source::from_vec("a.cap", b.to_vec()));
            open(&source, "a".into())
        };
        for second in [true, false] {
            let b = made(second);
            let own = show(read(&b));
            assert_eq!(own[0][1], "2020-09-13 20:26:40.25");
            assert_eq!(own[0][2..6], ["192.168.1.2", "9.9.9.9", "DNS", "99"]);
            assert_eq!(own[1][1], "2020-09-13 20:26:42.25");
            assert_eq!(own[1][4], if second { "ETW" } else { "DNS" });
            for n in 6..b.len() {
                drop(read(&b[..n]));
            }
            // 压缩过的。
            let mut z = flate2::write::GzEncoder::new(Vec::new(), Default::default());
            std::io::Write::write_all(&mut z, &b).unwrap();
            let z = z.finish().unwrap();
            let inner = unpacked(&Source::from_vec("a.cap.gz", z.clone())).unwrap();
            assert_eq!(
                (inner.bytes(), inner.path().to_str()),
                (&b[..], Some("a.cap"))
            );
            assert!(unpacked(&Source::from_vec("a.gz", z[..9].to_vec())).is_none());
        }
    }

    #[test]
    fn names_that_point_back() {
        let mut b = vec![0, 1, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        b.extend(b"\x01a\x02cn\0\0\x01\0\x01");
        b.extend([0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 9, 0, 4, 1, b'b', 0xC0, 14]);
        b.extend([0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 9, 0, 4, 1, 2, 3, 4]);
        let mut p = Packet::default();
        p.names("DNS", &b).unwrap();
        assert_eq!(p.says, "Response A a.cn CNAME b.cn A 1.2.3.4");
        // 自己指着自己的。
        assert!(domain(&[0xC0, 0], &mut 0).is_none());
    }
}
