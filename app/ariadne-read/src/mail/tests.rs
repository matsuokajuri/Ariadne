use std::collections::BTreeMap;

use specular_core::CancelToken;

use super::*;
use crate::web;

fn bodies(l: &Letter) -> Vec<&str> {
    l.bodies
        .iter()
        .map(|b| match b {
            Body::Html(t) | Body::Text(t) => t.as_str(),
        })
        .collect()
}

fn png() -> Vec<u8> {
    let image = crate::pixels::Rgba {
        w: 2,
        h: 2,
        data: [0, 128, 255, 255].repeat(4),
    };
    crate::office::png(&image).unwrap()
}

fn coded(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}

/// 一封什么都有的信：中文主题切成两截，网页正文带图片，附件的名字分成几段写，还夹着一封信。
fn whole() -> String {
    // “测试邮件”的 GB2312 字节，从第三个字中间切开。
    let subject = encoding_rs::GBK.encode("测试邮件").0;
    let (a, b) = (coded(&subject[..5]), coded(&subject[5..]));
    let html = "<html><head><meta http-equiv=\"refresh\" content=\"0;url=https://x.y\"></head><body bgcolor=white><p>你好，<b>世界</b></p><img src=\"cid:one@x\"><img src=\"https://example.com/track.gif\"></body></html>";
    format!(
        "Received: from a\r\n\tby b\r\nFrom: =?utf-8?B?{who}?= <zhang@example.com>\r\nTo: \"Li, Si\" <li@example.com>,\r\n wang@example.com (Wang Wu)\r\nCc: Team: a@x.y, b@x.y;\r\nSubject: =?gb2312?B?{a}?=\r\n =?gb2312?B?{b}?= Re\r\nDate: Wed, 5 Apr 2023 10:20:30 +0800 (CST)\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"m1\"\r\n\r\npreamble\r\n--m1\r\nContent-Type: multipart/alternative; boundary=m1.a\r\n\r\n--m1.a\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nplain text\r\n--m1.a\r\nContent-Type: multipart/related; boundary=\"rel\"\r\n\r\n--rel\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{html}\r\n--rel\r\nContent-Type: image/png\r\nContent-ID: <one@x>\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n--rel--\r\n--m1.a--\r\n--m1\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment;\r\n filename*0*=utf-8''%E6%8A%A5;\r\n filename*1*=%E5%91%8A;\r\n filename*2=.pdf\r\n\r\nabc\r\n--m1\r\nContent-Type: message/rfc822\r\n\r\nFrom: x@y.z\r\nTo: q@y.z\r\nSubject: inner\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nsecond =C3=A9 letter=\r\n goes on\r\n--m1--\r\ntail",
        who = coded("张三".as_bytes()),
        html = coded(html.as_bytes()),
        png = coded(&png()),
    )
}

#[test]
fn a_letter_comes_apart() {
    let l = mime::letter(whole().as_bytes());
    assert_eq!(l.subject, "测试邮件 Re");
    let who = |n: &str, m: &str| (n.to_owned(), m.to_owned());
    assert_eq!(l.from, [who("张三", "zhang@example.com")]);
    assert_eq!(
        l.to,
        [
            who("Li, Si", "li@example.com"),
            who("Wang Wu", "wang@example.com")
        ]
    );
    assert_eq!(l.cc, [who("", "a@x.y"), who("", "b@x.y")]);
    assert_eq!(l.date.map(stamp).as_deref(), Some("2023-04-05T02:20"));
    let b = bodies(&l);
    assert!(b.len() == 1 && b[0].contains("你好，<b>世界</b>"), "{b:?}");
    let names: Vec<_> = l
        .files
        .iter()
        .map(|f| (f.name.as_str(), f.data.len()))
        .collect();
    assert_eq!(names, [("", png().len()), ("报告.pdf", 3)]);
    assert_eq!(l.inside.len(), 1);
    assert_eq!(bodies(&l.inside[0]), ["second é letter goes on"]);
}

#[test]
fn old_ways_of_writing_text() {
    assert_eq!(
        words::decode(b"~{<:Ky2;S{#,NpJ)l6HK!#~}bye.~~", Some("hz-gb-2312")),
        "己所不欲，勿施於人。bye.~"
    );
    assert_eq!(
        words::decode(b"Hi Mom -+Jjo--!+-", Some("utf-7")),
        "Hi Mom -\u{263A}-!+"
    );
    let jis = encoding_rs::ISO_2022_JP.encode("日本語").0;
    assert_eq!(words::decode(&jis, Some("iso-2022-jp")), "日本語");
    let gbk = encoding_rs::GBK
        .encode("没有说明编码的一封中文信，内容足够长，看得出来。")
        .0;
    assert!(words::decode(&gbk, None).starts_with("没有说明"));
    assert!(words::decode(&gbk, Some("us-ascii")).starts_with("没有说明"));
    assert_eq!(
        words::header(b"=?utf-8?Q?a=5Fb_c?= x =?bad"),
        "a_b c x =?bad"
    );
    assert_eq!(
        mime::when("Tue Jul  1 10:52:37 2003").map(stamp).as_deref(),
        Some("2003-07-01T10:52")
    );
    assert_eq!(
        mime::when("1 Jul 99 23:59 -0700").map(stamp).as_deref(),
        Some("1999-07-02T06:59")
    );
    assert_eq!(mime::when("yesterday"), None);
    let flowed = b"From: a@b.c\nTo: d@e.f\nContent-Type: text/plain; format=flowed\n\n> one \n> two\nthree \nfour\n\nend";
    assert_eq!(
        bodies(&mime::letter(flowed)),
        ["> one two\nthree four\n\nend"]
    );
    let uu = b"From: a@b.c\nTo: d@e.f\n\nlook\nbegin 644 cat.txt\n#0V%T\n`\nend\nbye\n";
    let l = mime::letter(uu);
    assert_eq!(
        (l.files[0].name.as_str(), &l.files[0].data[..]),
        ("cat.txt", &b"Cat"[..])
    );
    assert_eq!(bodies(&l), ["look\nbye\n"]);
}

#[test]
fn a_mailbox_splits_into_letters() {
    let one = |n: u32| {
        format!(
            "From a@b.c Tue Jul  1 10:52:37 2003\nFrom: a@b.c\nSubject: no {n}\nTo: x@y.z\n\nline\n>From here\n\nFrom now on nothing\n\n"
        )
    };
    let all: String = (0..3).map(one).collect();
    let (l, n) = letters(all.as_bytes(), "mbox").unwrap();
    assert_eq!((l.len(), n), (3, 3));
    assert_eq!(l[2].subject, "no 2");
    assert!(bodies(&l[0])[0].contains("\nFrom here\n\nFrom now on nothing"));
    assert!(letters(b"From nowhere 10:00\n\nplain text", "mbox").is_none());
    let apple = b"49\nFrom: a@b.c\nTo: d@e.f\nSubject: x\n\nbody of the lett<plist/>";
    let (l, _) = letters(apple, "emlx").unwrap();
    assert_eq!(bodies(&l[0]), ["body of the let"]);
}

#[test]
fn signed_and_sealed() {
    let der = |k: u8, b: &[u8]| {
        let mut o = vec![k, 0x82];
        o.extend((b.len() as u16).to_be_bytes());
        o.extend_from_slice(b);
        o
    };
    let oid = |n: u8| der(6, &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 7, n]);
    // 内容分成两段写，长度不写，用两个零结尾。
    let mut octets = vec![0x24, 0x80];
    octets.extend(der(4, b"Content-Type: text/plain\r\n\r\nsig"));
    octets.extend(der(4, b"ned"));
    octets.extend([0, 0]);
    let own = der(0x30, &[oid(1), der(0xA0, &octets)].concat());
    let signed = der(
        0x30,
        &[der(2, &[1]), der(0x31, &[]), own, der(0x31, &[])].concat(),
    );
    let whole = der(0x30, &[oid(2), der(0xA0, &signed)].concat());
    let text = format!(
        "From: a@b.c\nTo: d@e.f\nContent-Type: application/pkcs7-mime; smime-type=signed-data\nContent-Transfer-Encoding: base64\n\n{}",
        coded(&whole)
    );
    let l = mime::letter(text.as_bytes());
    assert_eq!((bodies(&l), l.locked), (vec!["signed"], false));
    let l = mime::letter(b"From: a@b.c\nTo: d@e.f\nContent-Type: application/pkcs7-mime\n\nxx");
    assert!(l.locked);
}

/// 一份复合文档，每条流都单独占扇区。
pub(crate) fn compound(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    const NONE: u32 = u32::MAX;
    let mut tree: BTreeMap<String, Vec<(String, Option<usize>)>> = BTreeMap::new();
    for (i, (path, _)) in files.iter().enumerate() {
        let mut at = String::new();
        let parts: Vec<&str> = path.split('/').collect();
        for (n, p) in parts.iter().enumerate() {
            let own = tree.entry(at.clone()).or_default();
            if !own.iter().any(|o| o.0 == *p) {
                own.push(((*p).to_owned(), (n + 1 == parts.len()).then_some(i)));
            }
            at = format!("{at}{p}/");
        }
    }
    // 名字、种类、下一个、孩子、哪个文件。
    let mut dir: Vec<(String, u8, u32, u32, Option<usize>)> =
        vec![("Root Entry".into(), 5, NONE, NONE, None)];
    let mut open = vec![(0usize, String::new())];
    while let Some((parent, at)) = open.pop() {
        let mut last = None;
        for (name, file) in tree.get(&at).into_iter().flatten() {
            let n = dir.len();
            dir.push((
                name.clone(),
                if file.is_some() { 2 } else { 1 },
                NONE,
                NONE,
                *file,
            ));
            match last {
                None => dir[parent].3 = n as u32,
                Some(l) => {
                    let l: usize = l;
                    dir[l].2 = n as u32;
                }
            }
            last = Some(n);
            if file.is_none() {
                open.push((n, format!("{at}{name}/")));
            }
        }
    }
    let sectors = |n: usize| n.div_ceil(512);
    let dirs = sectors(dir.len() * 128);
    let data: usize = files.iter().map(|f| sectors(f.1.len())).sum();
    let fats = (dirs + data + 8).div_ceil(127);
    let mut fat = vec![0xFFFF_FFFD_u32; fats];
    let mut chain = |n: usize| {
        let first = fat.len() as u32;
        fat.extend((1..n as u32).map(|i| first + i));
        if n > 0 {
            fat.push(0xFFFF_FFFE);
        }
        first
    };
    let dir_at = chain(dirs);
    let starts: Vec<u32> = files.iter().map(|f| chain(sectors(f.1.len()))).collect();
    let mut out = vec![0; 512];
    out[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let mut half = |i: usize, v: u16| out[i..i + 2].copy_from_slice(&v.to_le_bytes());
    for (i, v) in [(24, 0x3E), (26, 3), (28, 0xFFFE), (30, 9), (32, 6)] {
        half(i, v);
    }
    let mut word = |i: usize, v: u32| out[i..i + 4].copy_from_slice(&v.to_le_bytes());
    for (i, v) in [
        (44, fats as u32),
        (48, dir_at),
        (56, 0),
        (60, 0xFFFF_FFFE),
        (68, 0xFFFF_FFFE),
    ] {
        word(i, v);
    }
    for i in 0..109 {
        word(76 + i * 4, if i < fats { i as u32 } else { NONE });
    }
    fat.resize(fats * 128, NONE);
    out.extend(fat.iter().flat_map(|v| v.to_le_bytes()));
    for (name, kind, next, child, file) in &dir {
        let mut e = [0u8; 128];
        for (i, u) in name.encode_utf16().enumerate() {
            e[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        e[64..66].copy_from_slice(&((name.len() as u16 + 1) * 2).to_le_bytes());
        (e[66], e[67]) = (*kind, 1);
        e[68..72].copy_from_slice(&NONE.to_le_bytes());
        e[72..76].copy_from_slice(&next.to_le_bytes());
        e[76..80].copy_from_slice(&child.to_le_bytes());
        let (at, len) = file.map_or((0xFFFF_FFFE, 0), |f| (starts[f], files[f].1.len()));
        e[116..120].copy_from_slice(&at.to_le_bytes());
        e[120..124].copy_from_slice(&(len as u32).to_le_bytes());
        out.extend(e);
    }
    out.resize(512 * (1 + fats + dirs), 0);
    for (_, b) in files {
        out.extend_from_slice(b);
        out.resize(out.len().next_multiple_of(512), 0);
    }
    out
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// 不压缩的富文本，照压缩过的写法。
fn packed(rtf: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [rtf.len() as u32 + 12, rtf.len() as u32, 0x7546_5A4C, 0] {
        out.extend(v.to_le_bytes());
    }
    for part in rtf.chunks(8) {
        out.push(0);
        out.extend_from_slice(part);
    }
    out
}

#[test]
fn outlook_letters_read_the_same() {
    let fixed = |head: usize, all: &[(u16, u16, u64)]| {
        let mut b = vec![0; head];
        for (kind, id, v) in all {
            b.extend(kind.to_le_bytes());
            b.extend(id.to_le_bytes());
            b.extend([6, 0, 0, 0]);
            b.extend(v.to_le_bytes());
        }
        b
    };
    let time = (1_680_661_230u64 + 11_644_473_600) * 10_000_000;
    let rtf = b"{\\rtf1\\ansi\\ansicpg936\\fromhtml1 \\deff0{\\fonttbl{\\f0 A;}}{\\*\\htmltag64 <p>}\\htmlrtf {\\b\\htmlrtf0 \\'c4\\'e3\\'ba\\'c3\\htmlrtf }\\htmlrtf0 {\\*\\htmltag84 &nbsp;}\\u8364 ?{\\*\\htmltag72 </p>}}";
    let s = |p: &str, b: Vec<u8>| (p.to_owned(), b);
    let files = [
        s(
            "__properties_version1.0",
            fixed(32, &[(0x40, 0x39, time), (3, 0x3FFD, 936)]),
        ),
        s("__nameid_version1.0/__substg1.0_00020102", vec![0; 16]),
        s(
            "__substg1.0_0037001E",
            encoding_rs::GBK.encode("会议纪要").0.into_owned(),
        ),
        s("__substg1.0_0042001F", wide("张三")),
        s("__substg1.0_0065001F", wide("/O=ORG/CN=ZHANG")),
        s("__substg1.0_5D02001F", wide("zhang@example.com")),
        s("__substg1.0_1000001F", wide("plain")),
        s("__substg1.0_10090102", packed(rtf)),
        s(
            "__recip_version1.0_#00000000/__properties_version1.0",
            fixed(8, &[(3, 0x0C15, 1)]),
        ),
        s(
            "__recip_version1.0_#00000000/__substg1.0_3001001F",
            wide("李四"),
        ),
        s(
            "__recip_version1.0_#00000001/__properties_version1.0",
            fixed(8, &[(3, 0x0C15, 2)]),
        ),
        s(
            "__recip_version1.0_#00000001/__substg1.0_39FE001F",
            wide("w@x.y"),
        ),
        s(
            "__attach_version1.0_#00000000/__properties_version1.0",
            fixed(8, &[]),
        ),
        s(
            "__attach_version1.0_#00000000/__substg1.0_3707001F",
            wide("表.xlsx"),
        ),
        s(
            "__attach_version1.0_#00000000/__substg1.0_37010102",
            vec![7; 5000],
        ),
        s(
            "__attach_version1.0_#00000001/__properties_version1.0",
            fixed(8, &[]),
        ),
        s(
            "__attach_version1.0_#00000001/__substg1.0_3701000D/__properties_version1.0",
            fixed(24, &[]),
        ),
        s(
            "__attach_version1.0_#00000001/__substg1.0_3701000D/__substg1.0_0037001F",
            wide("里面的信"),
        ),
    ];
    let b = compound(&files);
    let l = mapi::msg(&b).unwrap();
    assert_eq!(l.subject, "会议纪要");
    let who = |n: &str, m: &str| (n.to_owned(), m.to_owned());
    assert_eq!(l.from, [who("张三", "zhang@example.com")]);
    assert_eq!(
        (&l.to[..], &l.cc[..]),
        (&[who("李四", "")][..], &[who("", "w@x.y")][..])
    );
    assert_eq!(l.date, Some(1_680_661_230));
    assert_eq!(bodies(&l), ["<p>你好&nbsp;€</p>"]);
    assert_eq!(
        (l.files[0].name.as_str(), l.files[0].data.len()),
        ("表.xlsx", 5000)
    );
    assert_eq!(l.inside[0].subject, "里面的信");

    // 没有裹着网页的富文本。
    let rich = b"{\\rtf1\\ansi{\\fonttbl{\\f0\\fcharset134 S;}}{\\colortbl;\\red255\\green0\\blue0;}\\f0\\cf1\\b \\'c4\\'e3\\b0\\cf0  \\u-10179?\\u-8704?\\par end}";
    let html = rtf::html(&rtf::unpack(&packed(rich)).unwrap()).unwrap();
    assert!(
        html.contains("font-weight:bold;color:#ff0000;\">你</span>"),
        "{html}"
    );
    assert!(html.contains('😀') && html.contains("end"), "{html}");
}

#[test]
fn a_winmail_attachment_opens() {
    let attribute = |level: u8, id: u32, b: &[u8]| {
        let mut o = vec![level];
        o.extend(id.to_le_bytes());
        o.extend((b.len() as u32).to_le_bytes());
        o.extend_from_slice(b);
        o.extend([0, 0]);
        o
    };
    let long = |id: u16, kind: u16, b: &[u8]| {
        let mut o = Vec::new();
        o.extend(kind.to_le_bytes());
        o.extend(id.to_le_bytes());
        o.extend(1u32.to_le_bytes());
        o.extend((b.len() as u32).to_le_bytes());
        o.extend_from_slice(b);
        o.resize(o.len().next_multiple_of(4), 0);
        o
    };
    let html = long(0x1013, 0x102, b"<p>rich body</p>");
    let name = long(0x3707, 0x1F, &wide("名单.csv"));
    let whole = [
        0x223E_9F78_u32.to_le_bytes().to_vec(),
        vec![1, 0],
        attribute(1, 0x0006_9003, &[&1u32.to_le_bytes()[..], &html].concat()),
        attribute(2, 0x0006_9002, &[0; 14]),
        attribute(2, 0x0001_8010, b"NAME~1.CSV\0"),
        attribute(2, 0x0006_800F, b"a,b"),
        attribute(2, 0x0006_9005, &[&1u32.to_le_bytes()[..], &name].concat()),
    ]
    .concat();
    let text = format!(
        "From: a@b.c\nTo: d@e.f\nContent-Type: multipart/mixed; boundary=x\n\n--x\n\nplain\n--x\nContent-Type: application/ms-tnef; name=winmail.dat\nContent-Transfer-Encoding: base64\n\n{}\n--x--",
        coded(&whole)
    );
    let l = mime::letter(text.as_bytes());
    assert_eq!(bodies(&l), ["<p>rich body</p>"]);
    assert_eq!(
        (l.files[0].name.as_str(), &l.files[0].data[..]),
        ("名单.csv", &b"a,b"[..])
    );
}

const CALENDAR: &str = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:工作\r\nBEGIN:VTIMEZONE\r\nTZID:Asia/Tokyo\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nSUMMARY:后一件\\, 第二\r\nDTSTART;TZID=Asia/Tokyo:20230406T090000\r\nDURATION:PT1H30M\r\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=5\r\nBEGIN:VALARM\r\nDESCRIPTION:响铃\r\nEND:VALARM\r\nDESCRIPTION:说明第一行\\n第二\r\n 行\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:放假\r\nDTSTART;VALUE=DATE:20230405\r\nDTEND;VALUE=DATE:20230408\r\nORGANIZER;CN=\"张: 三\":mailto:z@x.y\r\nATTENDEE:MAILTO:q@x.y\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[test]
fn calendars_and_cards() {
    let e = calendar::events(CALENDAR);
    assert_eq!(calendar::title(CALENDAR).as_deref(), Some("工作"));
    assert_eq!(e.len(), 2);
    assert_eq!(
        (
            e[0].title.as_str(),
            e[0].start.as_deref(),
            e[0].end.as_deref()
        ),
        ("放假", Some("2023-04-05"), Some("2023-04-07"))
    );
    assert_eq!(
        (e[0].host.as_str(), &e[0].people[..], e[0].cancelled),
        ("张: 三 <z@x.y>", &["q@x.y".to_owned()][..], true)
    );
    assert_eq!(
        (
            e[1].title.as_str(),
            e[1].start.as_deref(),
            e[1].end.as_deref()
        ),
        (
            "后一件, 第二",
            Some("2023-04-06T09:00 (Tokyo)"),
            Some("2023-04-06T10:30 (Tokyo)")
        )
    );
    assert_eq!(e[1].note, "说明第一行\n第二行");
    assert!(
        e[1].repeat.contains('2') && e[1].repeat.contains("周一") && e[1].repeat.contains('5'),
        "{}",
        e[1].repeat
    );

    let photo = coded(&png());
    let text = format!(
        "BEGIN:VCARD\nVERSION:2.1\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=E5=BC=A0;=\n=E4=B8=89;;;\nTEL;CELL:123\nitem1.EMAIL;TYPE=WORK:a@b.c\nORG:某公司;研发\nPHOTO;ENCODING=BASE64;PNG:{}\n {}\n\nEND:VCARD\nBEGIN:VCARD\nFN:Ann Lee\nBDAY:19900102\nEND:VCARD\n",
        &photo[..40],
        &photo[40..]
    );
    let c = calendar::cards(&text);
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].name, "张三");
    assert_eq!(c[0].photo.as_deref(), Some(&png()[..]));
    let f: Vec<_> = c[0].fields.iter().map(|f| (f.0, f.1.as_str())).collect();
    assert_eq!(
        f,
        [
            (Field::Phone, "123"),
            (Field::Mail, "a@b.c"),
            (Field::Company, "某公司"),
            (Field::Department, "研发")
        ]
    );
    assert_eq!(
        (c[1].name.as_str(), &c[1].fields[..]),
        ("Ann Lee", &[(Field::Birthday, "1990-01-02".to_owned())][..])
    );
}

#[test]
fn letters_are_laid_out() {
    if web::typesetter().is_none() {
        return;
    }
    let text = |s: &dyn Session| -> String {
        s.page_text(&CancelToken::new())
            .unwrap()
            .unwrap()
            .chars
            .iter()
            .collect()
    };
    let open =
        |name: &str, b: &[u8]| crate::open(Arc::new(Source::from_vec(name, b.to_vec()))).unwrap();
    let s = open("a.eml", whole().as_bytes());
    assert_eq!(s.page_count(), 2);
    let first = text(&*s);
    for want in [
        "测试邮件 Re",
        "张三",
        "zhang@example.com",
        "报告.pdf",
        "你好，世界",
    ] {
        assert!(first.contains(want), "{want}：{first}");
    }
    assert!(!first.contains("plain text"));
    assert!(text(&*s.open_page(1).unwrap()).contains("second é letter"));
    let c = s.contents().unwrap();
    let list: Vec<_> = c.iter().map(|e| (&*e.title, e.depth, e.page)).collect();
    assert_eq!(list, [("测试邮件 Re", 0, Some(0)), ("inner", 1, Some(1))]);
    // 一张图片在信里，一张在网上。
    let lacks = crate::missing(&*s, false);
    assert!(lacks.iter().any(|l| l.contains("报告.pdf")), "{lacks:?}");
    assert!(lacks.iter().any(|l| l.contains("1 个图片")), "{lacks:?}");
    let s = open("a.ics", CALENDAR.as_bytes());
    let t = text(&*s);
    assert!(
        t.contains("工作") && t.contains("放假") && t.contains("2023-04-05 – 2023-04-07"),
        "{t}"
    );
    let s = open("a.vcf", b"BEGIN:VCARD\nFN:Ann Lee\nTEL:12\nEND:VCARD\n");
    assert!(text(&*s).contains("Ann Lee"));
}

/// 只有文字的信几封合着印，中间夹着网页的单独印：次序、目录和每封的内容都不乱。
#[test]
fn letters_printed_together() {
    if web::typesetter().is_none() {
        return;
    }
    let mut all = String::new();
    for i in 0..23 {
        let (kind, body) = match i {
            7 | 9 => ("html", format!("<p style='color:red'>Body{i}x")),
            // 一页放不下的。
            4 => ("plain", format!("Body{i}x\n") + &"line\n".repeat(90)),
            _ => ("plain", format!("Body{i}x")),
        };
        all += &format!(
            "From a@b.c Mon Jan  1 00:00:00 2024\nFrom: a@b.c\nSubject: No  {i}\n\
             Content-Type: text/{kind}\n\n{body}\n\n"
        );
    }
    let source = Arc::new(Source::from_vec("many.mbox", all.into_bytes()));
    let s = crate::open(source).unwrap();
    let list = s.contents().unwrap();
    assert_eq!(list.len(), 23);
    assert!(s.page_count() > 23);
    for (i, e) in list.iter().enumerate() {
        assert!(e.title.ends_with(&format!(" {i}")), "{i} {}", e.title);
        let page = s.open_page(e.page.unwrap()).unwrap();
        let words = page.page_text(&CancelToken::new()).unwrap().unwrap();
        let words: String = words.chars.iter().collect();
        assert!(words.contains(&format!("Body{i}x")), "{i} {words}");
    }
}

/// 照规范手写的几份邮箱，打在一个包里。
fn boxes() -> BTreeMap<String, Vec<u8>> {
    let pack = include_bytes!("samples/boxes.zip").to_vec();
    let pack = specular_archive::Archive::from_bytes(pack, Default::default()).unwrap();
    let all = pack.entries().iter().enumerate();
    all.map(|(i, e)| (e.name.clone(), pack.read(i).unwrap()))
        .collect()
}

#[test]
fn outlook_mailboxes() {
    let all = boxes();
    // 新旧三种格式、两种打乱的办法，内容都一样。
    for name in ["wide.pst", "ansi.pst", "new.ost"] {
        let folders = pst::read(&all[name], 100).unwrap().unwrap();
        let names: Vec<(&str, u32)> = folders.iter().map(|f| (f.name.as_str(), f.depth)).collect();
        let want = [
            ("个人文件夹顶部", 0),
            ("收件箱", 0),
            ("项目", 1),
            ("二〇二四", 2),
            ("已发送邮件", 0),
            ("日历", 0),
            ("联系人", 0),
            ("空的", 0),
        ];
        assert_eq!(names, want, "{name}");
        let l = &folders[1].letters[0];
        assert_eq!(l.subject, "RE: 项目进展");
        assert_eq!(l.from, [("张三".into(), "zhang@example.com".into())]);
        assert_eq!((l.to.len(), l.cc.len(), l.bcc.len()), (3, 1, 1));
        assert_eq!(l.to[2].1, "zhou@example.com");
        assert_eq!(l.date, Some(1_709_631_000));
        // 正文比一块长，分在几块里。
        assert!(bodies(l)[0].ends_with("很长的正文。</p></body></html>"));
        assert_eq!(l.files[0].id.as_deref(), Some("pic@1"));
        assert!(l.files[0].data.starts_with(b"\x89PNG"));
        // 不显示的附件不读进来，只说多大。
        assert!(l.files[1].data.is_empty() && l.files[1].size > Some(9000));
        assert_eq!(folders[1].letters[1].inside[0].subject, "里面的信");
        assert_eq!(folders[1].list[1].who, "王五");
        assert_eq!(folders[5].letters[0].events[0].place, "三楼会议室");
        assert!(
            folders[5].list[0]
                .when
                .as_ref()
                .unwrap()
                .starts_with("2024-03-08")
        );
        assert_eq!(folders[6].letters[0].card.as_ref().unwrap().fields.len(), 4);
        let few = pst::read(&all[name], 2).unwrap().unwrap();
        let shown = |i: usize| (few[i].letters.len(), few[i].list.len());
        assert_eq!([shown(1), shown(4), shown(3)], [(1, 2), (1, 1), (0, 1)]);
    }
}

#[test]
fn a_mailbox_with_a_password_asks_for_it() {
    let b = &boxes()["locked.pst"];
    let r = pst::read(b, 10).unwrap();
    assert!(r.is_err_and(|e| crate::keys::is_locked(&e)));
    crate::keys::remember("密码1");
    let r = pst::read(b, 10).unwrap();
    crate::keys::forget("密码1");
    assert_eq!(r.unwrap().len(), 8);
}

#[test]
fn a_broken_mailbox_is_refused_quietly() {
    for (name, b) in &boxes() {
        if !["pst", "ost", "dbx"].contains(&&name[name.len() - 3..]) {
            continue;
        }
        for cut in [
            16,
            600,
            b.len() / 3,
            b.len() / 2,
            b.len().saturating_sub(700),
        ] {
            let mut b = b.clone();
            if name.ends_with("dbx") {
                b.truncate(cut);
                let _ = boxes::express(&b);
                continue;
            }
            b[cut..].iter_mut().step_by(37).for_each(|c| *c ^= 0x5A);
            let _ = pst::read(&b, 10);
            b.truncate(cut);
            let _ = pst::read(&b, 10);
        }
    }
}

#[test]
fn mailboxes_of_other_programs() {
    let all = boxes();
    let letters = boxes::express(&all["Inbox.dbx"]).unwrap();
    let subjects: Vec<String> = letters.iter().map(|b| mime::letter(b).subject).collect();
    assert_eq!(subjects, ["Letter 0", "Letter 1", "Letter 2"]);
    assert!(letters[0].ends_with(b"More text. "));
    // 只记着有哪些文件夹的那种。
    let mut other = all["Inbox.dbx"].clone();
    other[4] = 0xC6;
    assert!(boxes::express(&other).is_none());

    let folders = boxes::olm(&all["mac.olm"], 2).unwrap();
    let names: Vec<(&str, u32)> = folders.iter().map(|f| (f.name.as_str(), f.depth)).collect();
    assert_eq!(names, [("Inbox", 0), ("Sub", 1), ("Sent Items", 0)]);
    let l = &folders[0].letters[0];
    assert_eq!(
        (l.subject.as_str(), l.from[0].0.as_str()),
        ("Mac 上的信", "小麦")
    );
    assert_eq!(l.date, Some(1_651_820_889));
    assert!(l.files[0].data.starts_with(b"\x89PNG") && l.files[0].id.as_deref() == Some("a1"));
    assert_eq!((folders[2].letters.len(), folders[2].list.len()), (0, 1));
}

#[test]
fn a_signed_file_opens_as_what_is_inside() {
    let all = boxes();
    let open = |name: &str| {
        let b = all[name].clone();
        crate::open(Arc::new(Source::from_vec(name, b))).unwrap()
    };
    let s = open("pic.png.p7m");
    assert_eq!(s.info().format, specular_decode::Format::Png);
    let text = open("note.txt.p7m").page_text(&CancelToken::new());
    let text: String = text.unwrap().unwrap().chars.iter().collect();
    assert!(text.contains("签名的文字文件"));
}

#[test]
fn evernote_notes() {
    let png = png();
    let hash = {
        use md5::Digest;
        let d = md5::Md5::digest(&png);
        d.iter().map(|b| format!("{b:02X}")).collect::<String>()
    };
    let text = format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE en-export SYSTEM "http://xml.evernote.com/pub/evernote-export4.dtd">
<en-export export-date="20230405T102000Z" application="Evernote" version="10">
<note><title>Shopping &amp; more</title><created>20230405T102000Z</created>
<updated>20230406T000000Z</updated><tag>home</tag><tag>list</tag>
<note-attributes><author>Ann</author><source-url>https://example.org/a</source-url></note-attributes>
<content><![CDATA[<?xml version="1.0"?><!DOCTYPE en-note SYSTEM "http://xml.evernote.com/pub/enml2.dtd">
<en-note style="color:navy"><div><en-todo checked="true"/>Milk</div><div><en-todo/>Bread&nbsp;x2</div><div/>
<en-media hash="{hash}" type="image/png" width="120px"/><en-crypt hint="a>b">AAAA</en-crypt>
<en-media type="application/pdf" hash="00"/>after</en-note>]]></content>
<resource><data encoding="base64">{}</data><mime>image/png</mime></resource>
<resource><data encoding="base64">JVBERi0=</data><mime>application/pdf</mime>
<resource-attributes><file-name>plan.pdf</file-name></resource-attributes></resource>
</note><note><title>Second</title><content>&lt;en-note&gt;plain&lt;/en-note&gt;</content></note></en-export>"##,
        coded(&png)
    );
    let mut told = Vec::new();
    let root = crate::office::xml::parse(&text).unwrap();
    let pages = notes::read(&root, &mut told).unwrap();
    assert_eq!(pages.len(), 2);
    let h = &pages[0].html;
    assert!(h.contains("<input type=\"checkbox\" checked>Milk"));
    assert!(h.contains("<input type=\"checkbox\">Bread&nbsp;x2</div><div></div>"));
    assert!(h.contains("<img src=\"p0\" width=\"120\">"));
    assert!(!h.contains("AAAA") && h.contains("after</div>"));
    assert!(h.contains("home, list") && h.contains("https://example.org/a"));
    assert_eq!(pages[0].files[0], png);
    assert_eq!(told.len(), 2);
    assert!(pages[1].html.contains(">plain</div>"));
    if crate::web::typesetter().is_some() {
        let s = crate::open(Arc::new(Source::from_vec("a.enex", text.into_bytes()))).unwrap();
        assert_eq!(s.contents().unwrap().len(), 2);
    }
}
