//! 只装着字幕的 Matroska（`.mks`）：一条字幕一张表，写着每句话从什么时候到什么时候。

use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::Source;

use super::pairs::Flat;
use super::{Datum, Made, Records, extent};

/// 时:分:秒.毫秒。
fn clock(us: i64) -> String {
    let ms = us.max(0) / 1000;
    let (s, ms) = (ms / 1000, ms % 1000);
    format!("{}:{:02}:{:02}.{ms:03}", s / 3600, s / 60 % 60, s % 60)
}

pub fn open(source: &Arc<Source>) -> Option<Made> {
    let all = specular_video::extras::read(source.bytes()).subtitles;
    if all.is_empty() {
        return None;
    }
    let (mut list, mut torn, mut pictures) = (Vec::new(), Vec::new(), 0);
    let (tracks, mut lines) = (all.len(), 0);
    for (i, s) in all.iter().enumerate() {
        let packets = (s.packets.iter()).map(|p| (p.start_us, p.dur_us, &*p.data));
        let Ok(track) = specular_subs::decode_stream(&s.info.codec, &s.private, packets) else {
            torn.push(tf!("不支持此字幕格式：{what}", what = s.info.codec));
            continue;
        };
        if track.is_bitmap() {
            pictures += 1;
            continue;
        }
        let rows: Vec<Vec<Datum>> = (track.cues.iter())
            .filter_map(|c| {
                let said = c.text()?.plain_text();
                Some(vec![
                    Datum::text(clock(c.start_us)),
                    Datum::text(clock(c.end_us)),
                    Datum::text(said),
                ])
            })
            .collect();
        lines += rows.len();
        let name = (s.info.name.clone())
            .or_else(|| s.info.lang.clone())
            .unwrap_or_else(|| tf!("字幕 {n}", n = i + 1));
        let heads = [t!("开始时间"), t!("结束时间"), t!("文字")];
        let heads = heads.map(str::to_owned).to_vec();
        let flat: Box<dyn Records> = Box::new(Flat { heads, rows });
        list.push((name, flat));
    }
    if pictures > 0 {
        torn.push(tf!("{n} 条图形字幕未显示", n = pictures));
    }
    if list.is_empty() {
        return Some(Err(crate::told(torn.swap_remove(0))));
    }
    let what = match tracks {
        1 => extent("Matroska", lines, 3),
        _ => "Matroska".to_owned(),
    };
    Some(Ok((what, list, torn)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EBML 的一块：编号照写，长度用八个字节。
    fn put(id: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((1u64 << 56 | data.len() as u64).to_be_bytes());
        out.extend(data);
        out
    }

    fn made(codec: &str) -> Vec<u8> {
        let track = [
            put(&[0xd7], &[1]),
            put(&[0x73, 0xc5], &[1]),
            put(&[0x83], &[0x11]),
            put(&[0x86], codec.as_bytes()),
            put(&[0x53, 0x6e], "对白".as_bytes()),
        ]
        .concat();
        let line = |at: i16, long: u16, s: &str| {
            let mut b = vec![0x81];
            b.extend(at.to_be_bytes());
            b.push(0);
            b.extend(s.as_bytes());
            let long = put(&[0x9b], &long.to_be_bytes());
            put(&[0xa0], &[put(&[0xa1], &b), long].concat())
        };
        let cluster = [
            put(&[0xe7], &[0]),
            line(500, 1500, "<i>你好</i>"),
            line(3000, 1000, "再见"),
        ];
        let body = [
            put(
                &[0x15, 0x49, 0xa9, 0x66],
                &put(&[0x2a, 0xd7, 0xb1], &1_000_000u32.to_be_bytes()),
            ),
            put(&[0x16, 0x54, 0xae, 0x6b], &put(&[0xae], &track)),
            put(&[0x1f, 0x43, 0xb6, 0x75], &cluster.concat()),
        ];
        let head = put(&[0x42, 0x82], b"matroska");
        [
            put(&[0x1a, 0x45, 0xdf, 0xa3], &head),
            put(&[0x18, 0x53, 0x80, 0x67], &body.concat()),
        ]
        .concat()
    }

    #[test]
    fn subtitles_alone() {
        let own = Arc::new(Source::from_vec("a.mks", made("S_TEXT/UTF8")));
        let (_, list, torn) = open(&own).unwrap().unwrap();
        assert!(torn.is_empty());
        assert_eq!((list.len(), &*list[0].0), (1, "对白"));
        let rows = list[0].1.read(0, 9, 0..3, false);
        let said: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(|d| &*d.text).collect())
            .collect();
        assert_eq!(
            said,
            [
                ["0:00:00.500", "0:00:02.000", "你好"],
                ["0:00:03.000", "0:00:04.000", "再见"]
            ]
        );
        assert!(crate::open(own).is_ok());
        let other = Arc::new(Source::from_vec("a.mks", made("S_IMAGE/ODD")));
        assert!(open(&other).unwrap().is_err());
        let whole = made("S_TEXT/UTF8");
        for n in 0..whole.len() {
            open(&Arc::new(Source::from_vec("a.mks", whole[..n].to_vec())));
        }
    }
}
