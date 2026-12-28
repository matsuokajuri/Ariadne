//! An HLS playlist saved on this computer, its segments beside it: joined into one file the
//! demuxers read. Nothing here opens a network address.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use specular_playlist::{path_from_file_uri, unescaped};

use crate::fmp4::{self, Defrag};
use crate::{aes128, hls, tsmux};

/// A sound rendition is put into its picture's file in memory; larger ones are left out.
const MAX_MERGED: u64 = 1 << 30;
/// The largest playlist read.
const MAX_LIST: u64 = 32 << 20;

/// Whether the M3U `text` is an HLS playlist: pieces of one film, not a list of songs.
pub fn is_hls(text: &str) -> bool {
    const TAGS: [&str; 4] = [
        "#EXT-X-STREAM-INF:",
        "#EXT-X-TARGETDURATION:",
        "#EXT-X-MEDIA-SEQUENCE:",
        "#EXT-X-MAP:",
    ];
    let line = |l: &str| TAGS.iter().any(|t| l.trim_start().starts_with(t));
    text.lines().any(line)
}

/// Why it can't be played.
#[derive(Debug)]
pub enum Error {
    /// It lists nothing.
    Empty,
    /// Nothing it lists is on this computer: some are network addresses, or all are lost.
    Missing {
        online: bool,
    },
    /// Encrypted, and the key is not here (or it is protected by a DRM system).
    Encrypted,
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    file: PathBuf,
    /// `(offset, length)`.
    range: Option<(u64, u64)>,
    key: Option<([u8; 16], [u8; 16])>,
    /// The initialisation section it needs.
    map: Option<Box<Piece>>,
}

/// The segments of a stream, all of them files here.
#[derive(Clone, Debug, Default)]
pub struct Stream {
    pieces: Vec<Piece>,
    /// Those of the sound, when it is apart from the picture.
    sound: Vec<Piece>,
    /// How many segments were not found.
    pub missing: usize,
    /// The sound is apart from the picture and can't be added to it.
    pub silent: bool,
}

/// The stream of the playlist `text`, which lies in `folder`: the best quality that is here.
pub fn read(text: &str, folder: &Path) -> Result<Stream, Error> {
    let master = match parse(text)? {
        hls::Playlist::Media(m) => return found(&m, folder),
        hls::Playlist::Master(m) => m,
    };
    if master.refusal().is_some() {
        return Err(Error::Encrypted);
    }
    let mut why = None;
    for v in master.by_bandwidth().into_iter().rev() {
        let mut s = match listed(&master.variants[v].uri, folder) {
            Ok(s) => s,
            Err(e) => {
                why.get_or_insert(e);
                continue;
            }
        };
        let apart = master.audio_for(v).and_then(|r| r.uri.as_deref());
        match apart.map(|uri| listed(uri, folder)) {
            Some(Ok(a)) => {
                s.sound = a.pieces;
                s.silent = s.size() > MAX_MERGED;
                if s.silent {
                    s.sound.clear();
                }
            }
            Some(Err(_)) => s.silent = true,
            None => {}
        }
        return Ok(s);
    }
    Err(why.unwrap_or(Error::Empty))
}

fn parse(text: &str) -> Result<hls::Playlist, Error> {
    hls::parse(text, "").map_err(|_| Error::Empty)
}

/// The stream of the media playlist `uri`.
fn listed(uri: &str, folder: &Path) -> Result<Stream, Error> {
    let missing = || Error::Missing {
        online: online(uri),
    };
    let file = find(uri, folder).ok_or_else(missing)?;
    let mut text = Vec::new();
    File::open(&file)?.take(MAX_LIST).read_to_end(&mut text)?;
    match parse(&String::from_utf8_lossy(&text))? {
        hls::Playlist::Media(m) => found(&m, file.parent().unwrap_or(folder)),
        hls::Playlist::Master(_) => Err(Error::Empty),
    }
}

fn found(m: &hls::Media, folder: &Path) -> Result<Stream, Error> {
    if m.refusal().is_some() {
        return Err(Error::Encrypted);
    }
    let mut keys: HashMap<&str, Option<[u8; 16]>> = HashMap::new();
    let mut s = Stream::default();
    for g in &m.segments {
        let Some(file) = find(&g.uri, folder) else {
            s.missing += 1;
            continue;
        };
        let key = if g.key.method == hls::Method::Aes128 {
            let uri = g.key.uri.as_deref().unwrap_or_default();
            let key = *keys.entry(uri).or_insert_with(|| key(uri, folder));
            let iv = g.key.iv.unwrap_or_else(|| hls::default_iv(g.sequence));
            Some((key.ok_or(Error::Encrypted)?, iv))
        } else {
            None
        };
        let map = g.map.as_ref().and_then(|m| {
            Some(Box::new(Piece {
                file: find(&m.uri, folder)?,
                range: m.range,
                key: None,
                map: None,
            }))
        });
        if g.map.is_some() && map.is_none() {
            // Nothing says how these samples are to be decoded.
            s.missing += 1;
            continue;
        }
        s.pieces.push(Piece {
            file,
            range: g.range,
            key,
            map,
        });
    }
    match m.segments.first() {
        None => Err(Error::Empty),
        Some(g) if s.pieces.is_empty() => Err(Error::Missing {
            online: online(&g.uri),
        }),
        _ => Ok(s),
    }
}

fn key(uri: &str, folder: &Path) -> Option<[u8; 16]> {
    let mut key = Vec::new();
    let f = File::open(find(uri, folder)?).ok()?;
    f.take(17).read_to_end(&mut key).ok()?;
    key.try_into().ok()
}

fn online(uri: &str) -> bool {
    uri.contains("://") && path_from_file_uri(uri).is_none()
}

/// The file `uri` names, as written or percent-encoded, with or without a query; else the one
/// of the same name in `folder` (programs that save a stream often keep its addresses).
/// Shares of other computers are not asked.
fn find(uri: &str, folder: &Path) -> Option<PathBuf> {
    let bare = uri.split(['?', '#']).next().unwrap_or(uri);
    let away = online(uri) || uri.starts_with("\\\\") || uri.starts_with("//");
    let written = [uri, bare].into_iter().filter(|_| !away);
    let written = written.map(|u| path_from_file_uri(u).unwrap_or_else(|| folder.join(u)));
    let name = bare.rsplit(['/', '\\']).next().filter(|n| !n.is_empty());
    let beside = name.map(|n| folder.join(n));
    let named = |p: PathBuf| {
        if p.is_file() {
            return Some(p);
        }
        unescaped(&p).filter(|p| p.is_file())
    };
    written.chain(beside).find_map(named)
}

impl Piece {
    fn len(&self) -> u64 {
        let whole = || self.file.metadata().map_or(0, |m| m.len());
        self.range.map_or_else(whole, |r| r.1)
    }

    fn open(&self) -> io::Result<io::Take<File>> {
        let mut f = File::open(&self.file)?;
        let (from, len) = self.range.unwrap_or((0, u64::MAX));
        if from > 0 {
            f.seek(SeekFrom::Start(from))?;
        }
        Ok(f.take(len))
    }

    fn read(&self) -> Result<Vec<u8>, Error> {
        let mut data = Vec::new();
        self.open()?.read_to_end(&mut data)?;
        if let Some((key, iv)) = &self.key {
            let n = aes128::decrypt(&mut data, key, iv).map_err(|_| Error::Encrypted)?;
            data.truncate(n);
        }
        Ok(data)
    }
}

impl Stream {
    /// How long the joined file is, about.
    pub fn size(&self) -> u64 {
        self.pieces.iter().chain(&self.sound).map(Piece::len).sum()
    }

    /// Writes them one after another, until `stop` says so. Files that go missing meanwhile
    /// are an error: what was written then ends there.
    pub fn join(&self, out: &mut dyn Write, stop: &dyn Fn() -> bool) -> Result<(), Error> {
        if !self.sound.is_empty()
            && let Some(both) = self.merged(stop)?
        {
            out.write_all(&both)?;
            return Ok(());
        }
        let mut map = None;
        for p in &self.pieces {
            if stop() {
                return Ok(());
            }
            if p.map != map {
                if let Some(m) = &p.map {
                    io::copy(&mut m.open()?, out)?;
                }
                map.clone_from(&p.map);
            }
            if p.key.is_some() {
                let data = p.read()?;
                out.write_all(&data[id3(&data)..])?;
                continue;
            }
            // Packed sound: a tag with its time in front of every piece.
            let mut f = p.open()?;
            let mut head = Vec::new();
            f.by_ref().take(10).read_to_end(&mut head)?;
            match id3(&head) {
                0 => out.write_all(&head)?,
                n => {
                    io::copy(
                        &mut f.by_ref().take((n - head.len()) as u64),
                        &mut io::sink(),
                    )?;
                }
            }
            io::copy(&mut f, out)?;
        }
        Ok(())
    }

    /// The picture with its sound. `None`: the picture has sound of its own, or the sound
    /// can't be added.
    fn merged(&self, stop: &dyn Fn() -> bool) -> Result<Option<Vec<u8>>, Error> {
        let all = |v: &[Piece]| -> Result<Vec<Vec<u8>>, Error> {
            let v = v.iter().take_while(|_| !stop());
            v.map(Piece::read).collect()
        };
        let (video, sound) = (all(&self.pieces)?, all(&self.sound)?);
        if stop() {
            return Ok(None);
        }
        let map = |p: &[Piece]| p.first().and_then(|p| p.map.clone());
        let (Some(a), Some(b)) = (map(&self.pieces), map(&self.sound)) else {
            return Ok(tsmux::add_sound(&video.concat(), &sound));
        };
        let mut d = Defrag::new();
        let mut put = |k: usize, init: &Piece, list: &[Vec<u8>]| -> Result<bool, Error> {
            let init = init.read()?;
            let ok = |r: Result<(), fmp4::Error>| r.is_ok();
            Ok(ok(d.add_init(k, &init)) && list.iter().all(|f| ok(d.add_fragment(k, f))))
        };
        let both = put(0, &a, &video)? && put(1, &b, &sound)?;
        Ok((both && !d.is_empty()).then(|| d.build()))
    }
}

/// The length of the ID3 tag at the start of `data`, 0 when there is none.
fn id3(data: &[u8]) -> usize {
    match data {
        [b'I', b'D', b'3', _, _, flags, a, b, c, d, ..] => {
            let n = [a, b, c, d].map(|x| usize::from(x & 0x7F));
            let size = n[0] << 21 | n[1] << 14 | n[2] << 7 | n[3];
            // With a footer.
            size + if flags & 0x10 != 0 { 20 } else { 10 }
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("specular-hls-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        d
    }

    fn joined(s: &Stream) -> Vec<u8> {
        let mut out = Vec::new();
        s.join(&mut out, &|| false).unwrap();
        out
    }

    #[test]
    fn a_list_of_songs_is_not_hls() {
        assert!(!is_hls("#EXTM3U\n#EXTINF:3,a\na.mp3\n"));
        assert!(is_hls(
            "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\na.ts\n"
        ));
    }

    #[test]
    fn segments_are_joined_in_order() {
        let d = folder("join");
        let put = |n: &str, b: &[u8]| std::fs::write(d.join(n), b).unwrap();
        put("init.mp4", b"[I]");
        put("sub/甲 1.m4s", b"one");
        put("all.m4s", b"..two!three");
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MAP:URI=\"init.mp4\"\n\
            #EXTINF:4,\nsub/%E7%94%B2%201.m4s?x=1\n#EXTINF:4,\n#EXT-X-BYTERANGE:4@2\nall.m4s\n\
            #EXTINF:4,\n#EXT-X-BYTERANGE:5\nall.m4s\n#EXTINF:4,\nlost.m4s\n#EXT-X-ENDLIST\n";
        let s = read(text, &d).unwrap();
        assert_eq!((s.missing, s.silent), (1, false));
        assert_eq!(joined(&s), b"[I]onetwo!three");
        // The addresses of the site it came from; the best quality that is here.
        put("low.m3u8", text.as_bytes());
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9\nhttps://h.example/high.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1\nhttps://h.example/low.m3u8?k=1\n";
        assert_eq!(joined(&read(master, &d).unwrap()), b"[I]onetwo!three");
        let away = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\nhttps://h.example/a.ts\n";
        assert!(matches!(
            read(away, &d),
            Err(Error::Missing { online: true })
        ));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn encrypted_segments_need_their_key() {
        let d = folder("key");
        let (key, plain) = ([7u8; 16], b"ID3\x04\0\0\0\0\0\x02xxsound");
        let sealed = aes128::encrypt(plain, &key, &hls::default_iv(5));
        std::fs::write(d.join("a.aac"), sealed).unwrap();
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:5\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"https://h.example/k.key\"\n#EXTINF:4,\na.aac\n";
        assert!(matches!(read(text, &d), Err(Error::Encrypted)));
        std::fs::write(d.join("k.key"), key).unwrap();
        assert_eq!(joined(&read(text, &d).unwrap()), b"sound");
        std::fs::remove_dir_all(d).unwrap();
    }
}
