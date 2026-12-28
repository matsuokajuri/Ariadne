//! 解码进程里干活的部分：听一句吩咐（[`Op`]），叫 ffmpeg 做，回一句话。
//!
//! 大块的东西（画面、声音、样本表）写进 [`Room`]，回话里只说有多大。

use std::ffi::CString;

use crate::ffmpeg::{self, Data, File, Packet, Room, Stream, Video, Voice};
use crate::wire::{In, Op, Out};

/// 位置的最高位：数据在自己存的副本里，不在文件里。
pub const KEPT: u64 = 1 << 63;
/// 副本最多存多少，防着一个文件吃光内存。
const MOST: usize = 1 << 30;
/// 样本数量的上限，防着坏文件。
const MANY: usize = 20_000_000;

pub struct Entry {
    pub offset: u64,
    pub size: u32,
    pub pts: i64,
    pub dts: i64,
    pub length: i64,
    pub key: bool,
}

impl Entry {
    /// 写出来有多长。
    const LONG: usize = 8 + 4 + 3 * 8 + 1;

    fn write(&self, to: &mut [u8]) {
        let parts = [
            &self.offset.to_le_bytes()[..],
            &self.size.to_le_bytes(),
            &self.pts.to_le_bytes(),
            &self.dts.to_le_bytes(),
            &self.length.to_le_bytes(),
            &[u8::from(self.key)],
        ];
        let mut at = 0;
        for p in parts {
            to[at..at + p.len()].copy_from_slice(p);
            at += p.len();
        }
    }

    fn read(b: &[u8; Entry::LONG]) -> Entry {
        let mut at = 0;
        let mut next = |n: usize| {
            let mut v = [0; 8];
            v[..n].copy_from_slice(&b[at..at + n]);
            at += n;
            v
        };
        Entry {
            offset: u64::from_le_bytes(next(8)),
            size: u64::from_le_bytes(next(4)) as u32,
            pts: i64::from_le_bytes(next(8)),
            dts: i64::from_le_bytes(next(8)),
            length: i64::from_le_bytes(next(8)),
            key: next(1)[0] != 0,
        }
    }
}

/// 一路流的样本，还没换算时间。
#[derive(Default)]
pub struct Table {
    pub list: Vec<Entry>,
    pub kept: Vec<u8>,
    /// 上一包的末尾：裸流是一包挨一包的。
    end: usize,
    pub side: Vec<u8>,
}

impl Table {
    /// 记下一包；太多了返回假。
    fn add(&mut self, data: &[u8], p: &Packet) -> bool {
        let n = p.data.len();
        let same = |at: usize| data.get(at..at.saturating_add(n)) == Some(p.data);
        let found = if !p.side.is_empty() {
            None
        } else if same(self.end) {
            Some(self.end)
        } else {
            // 位置有时指着这一块的头，数据在后面一点。
            usize::try_from(p.pos)
                .ok()
                .and_then(|at| (at..at.saturating_add(65)).find(|&k| same(k)))
        };
        let (offset, size) = match found {
            Some(at) => {
                self.end = at + n;
                (at as u64, n)
            }
            None => {
                let at = self.kept.len() as u64 | KEPT;
                self.kept.extend_from_slice(&p.side);
                self.kept.extend_from_slice(p.data);
                (at, p.side.len() + n)
            }
        };
        if self.list.is_empty() {
            self.side.clone_from(&p.side);
        }
        self.list.push(Entry {
            offset,
            size: u32::try_from(size).unwrap_or(0),
            pts: p.pts,
            dts: p.dts,
            length: p.length,
            key: p.key,
        });
        self.kept.len() <= MOST && self.list.len() <= MANY
    }

    /// 从收到的话里读回来：`body` 从那边拿大块的内容。
    pub fn receive(
        head: &mut In,
        at: &mut usize,
        body: &mut dyn FnMut(usize, usize) -> Option<Vec<u8>>,
    ) -> Option<Table> {
        let (count, kept) = (head.size()?, head.size()?);
        let side = head.bytes()?.to_vec();
        if count > MANY + 1 {
            return None;
        }
        let long = count * Entry::LONG;
        let list = body(*at, long)?;
        let kept_at = at.checked_add(long)?;
        let t = Table {
            list: list.as_chunks().0.iter().map(Entry::read).collect(),
            kept: body(kept_at, kept)?,
            end: 0,
            side,
        };
        *at = kept_at.checked_add(kept)?;
        Some(t)
    }
}

/// 把想要的几路从头到尾拆一遍；太大了返回 `None`。
fn read(f: &mut File, want: &[usize]) -> Option<Vec<Table>> {
    f.only(want);
    let mut all: Vec<Table> = want.iter().map(|_| Table::default()).collect();
    while let Some((p, data)) = f.next() {
        let Some(k) = want.iter().position(|w| *w == p.stream) else {
            continue;
        };
        if !all[k].add(data, &p) {
            return None;
        }
    }
    Some(all)
}

/// 头几包：是哪一路、附加数据、内容。
fn heads(f: &mut File, want: &[usize]) -> Vec<(usize, Vec<u8>, Vec<u8>)> {
    f.only(want);
    let mut out: Vec<(usize, Vec<u8>, Vec<u8>)> = Vec::new();
    for _ in 0..2000 {
        let Some((p, _)) = f.next() else { break };
        if out.iter().filter(|o| o.0 == p.stream).count() < 3 {
            out.push((p.stream, p.side.clone(), p.data.to_vec()));
        }
        if want
            .iter()
            .all(|w| out.iter().filter(|o| o.0 == *w).count() == 3)
        {
            break;
        }
    }
    out
}

/// 几包连在一起送来的，一包一包拿。
fn packets(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut i = In(data);
    std::iter::from_fn(move || i.bytes())
}

/// 一句回话：要的东西，或者为什么做不了。
pub type Answer = Result<Out, String>;

/// 手上开着的东西。
#[derive(Default)]
pub struct Works {
    movie: Option<File>,
    picture: Option<Video>,
    voice: Option<Voice>,
    heard: Vec<f32>,
    /// 听不听 [`TRIP`]。
    pub trips: bool,
}

impl Works {
    /// `data` 是跟着吩咐来的内容，`movie` 是送来的文件。
    pub fn answer(
        &mut self,
        ask: &[u8],
        data: &[u8],
        movie: Option<Data>,
        room: &mut dyn Room,
    ) -> Answer {
        let mut i = In(ask);
        let file = movie.as_ref().map_or(&b""[..], Data::bytes);
        if self.trips
            && let Some(what) = data.strip_prefix(TRIP).or(file.strip_prefix(TRIP))
        {
            return Ok(Out::default().text(&trip(&String::from_utf8_lossy(what))));
        }
        let op = i.byte().and_then(Op::of);
        let op = op.ok_or("the request makes no sense")?;
        let done = self.act(op, &mut i, data, movie, room);
        done.unwrap_or_else(|| Err("the request is incomplete".into()))
    }

    fn act(
        &mut self,
        op: Op,
        i: &mut In,
        data: &[u8],
        movie: Option<Data>,
        room: &mut dyn Room,
    ) -> Option<Answer> {
        let done = Out::default();
        Some(Ok(match op {
            Op::Probe => match ffmpeg::probe(data, &i.text()?) {
                Some(score) => done.num(score.into()),
                None => done.num(0),
            },
            Op::Movie => {
                let (name, deep) = (i.text()?, i.num()? != 0);
                self.movie = None;
                let Some(f) = File::open(movie?, &name, deep) else {
                    return Some(Err("not a movie".into()));
                };
                let (format, length, start) = f.whole();
                let (tags, streams) = (f.tags(), f.streams());
                self.movie = Some(f);
                let mut o = done.text(&format).num(length).num(start);
                o = o.size(tags.len());
                for (k, v) in &tags {
                    o = o.text(k).text(v);
                }
                o = o.size(streams.len());
                streams.iter().fold(o, |o, s| o.bytes(&s.pack()))
            }
            Op::Heads => {
                let all = heads(self.movie.as_mut()?, &i.sizes()?);
                let mut o = done.size(all.len());
                let mut body = Vec::new();
                for (k, side, data) in all {
                    o = o.size(k).bytes(&side).size(data.len());
                    body.extend(data);
                }
                room.take(body.len())?.copy_from_slice(&body);
                o
            }
            Op::Read => {
                let Some(all) = read(self.movie.as_mut()?, &i.sizes()?) else {
                    return Some(Err("too large".into()));
                };
                let long = |t: &Table| t.list.len() * Entry::LONG;
                let whole = all.iter().map(|t| long(t) + t.kept.len()).sum();
                let mut to = room.take(whole)?;
                let mut o = done;
                for t in all {
                    let (list, rest) = to.split_at_mut_checked(long(&t))?;
                    let slots = list.as_chunks_mut::<{ Entry::LONG }>().0;
                    slots.iter_mut().zip(&t.list).for_each(|(b, e)| e.write(b));
                    let (kept, rest) = rest.split_at_mut_checked(t.kept.len())?;
                    kept.copy_from_slice(&t.kept);
                    to = rest;
                    o = o.size(t.list.len()).size(t.kept.len()).bytes(&t.side);
                }
                o
            }
            Op::Pictures => {
                let name = CString::new(i.text()?).ok()?;
                let s = Stream::unpack(i.bytes()?)?;
                self.picture = None;
                match Video::open(Some(&*name).filter(|n| !n.is_empty()), s) {
                    Ok(v) => done.size(self.picture.insert(v).ahead()),
                    Err(e) => return Some(Err(e)),
                }
            }
            Op::Picture => match self.picture.as_mut()?.decode(data, room) {
                Some(p) => p.numbers().iter().fold(done, |o, n| o.num((*n).into())),
                None => done,
            },
            Op::Ahead => {
                self.picture.as_mut()?.start(data);
                done
            }
            Op::Sounds => {
                let name = CString::new(i.text()?).ok()?;
                let s = Stream::unpack(i.bytes()?)?;
                let block = i.size()?;
                return self.hear(ffmpeg::named_sound(&name, &s, block));
            }
            Op::AnySounds => {
                let s = Stream::unpack(i.bytes()?)?;
                return self.hear(ffmpeg::any_sound(&s, packets(data)));
            }
            Op::Sound | Op::Flush => {
                self.heard.clear();
                let v = self.voice.as_mut()?;
                let r = if op == Op::Sound {
                    v.decode(data, &mut self.heard)
                } else {
                    v.flush(&mut self.heard);
                    Ok(())
                };
                let to = room.take(self.heard.len() * 4)?;
                let slots = to.as_chunks_mut().0;
                slots
                    .iter_mut()
                    .zip(&self.heard)
                    .for_each(|(b, v): (&mut [u8; 4], _)| *b = v.to_le_bytes());
                done.size(self.heard.len())
                    .text(r.err().as_deref().unwrap_or_default())
            }
            Op::Reset => {
                if let Some(v) = &mut self.picture {
                    v.reset();
                }
                if let Some(v) = &mut self.voice {
                    v.reset();
                }
                done
            }
            Op::Late => {
                let s = Stream::unpack(i.bytes()?)?;
                done.size(ffmpeg::late(&s, packets(data)))
            }
            Op::Close => {
                (self.movie, self.picture, self.voice) = (None, None, None);
                self.heard = Vec::new();
                done
            }
        }))
    }

    fn hear(&mut self, opened: Result<(Voice, u16, u32), String>) -> Option<Answer> {
        self.voice = None;
        Some(opened.map(|(v, channels, rate)| {
            self.voice = Some(v);
            Out::default().num(channels.into()).num(rate.into())
        }))
    }
}

/// 测试时，一包数据这样开头就不解，去做后面写的那件事，见 [`trip`]。
pub const TRIP: &[u8] = b"\0ARItrip";

/// 测试用：做一件不该做、或者会出事的事，看关不关得住。
fn trip(what: &str) -> String {
    let (what, with) = what.split_once(' ').unwrap_or((what, ""));
    let told = |r: std::io::Result<()>| match r {
        Ok(()) => "allowed".to_owned(),
        Err(e) => format!("refused: {e}"),
    };
    match what {
        "abort" => std::process::abort(),
        "hang" => loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        },
        "fill" => {
            // 一直要内存，要到不给为止。
            let mut all: Vec<Vec<u8>> = Vec::new();
            loop {
                let mut v = Vec::new();
                if v.try_reserve_exact(64 << 20).is_err() {
                    return format!("refused: {} MiB", all.len() * 64);
                }
                v.resize(64 << 20, 1);
                all.push(v);
            }
        }
        "read" => told(std::fs::read(with).map(drop)),
        "list" => told(std::fs::read_dir(with).map(drop)),
        "write" => told(std::fs::write(with, b"x")),
        "connect" => {
            let Ok(to) = with.parse() else {
                return "unknown".into();
            };
            let wait = std::time::Duration::from_secs(1);
            told(std::net::TcpStream::connect_timeout(&to, wait).map(drop))
        }
        "run" => told(std::process::Command::new(with).spawn().map(drop)),
        _ => "unknown".into(),
    }
}
