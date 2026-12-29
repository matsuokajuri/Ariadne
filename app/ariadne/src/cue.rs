//! 整张唱片放在一个音乐文件里，每一首从哪里开始、叫什么，写在旁边的 .cue 里，
//! 或者写在音乐文件自己的标签里。

use std::path::{Component, Path, PathBuf};

use specular_video::cue::{Sheet, Track};

use crate::files;
use crate::tracks::Named;

/// 再大的就不是 .cue 了。
const LARGEST: u64 = 1 << 20;
/// 文件夹里别的名字的 .cue 最多看这么多个。
const MOST: usize = 64;

/// 一个音乐文件里的每一首：从第几秒开始，叫什么。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Album(pub Vec<(f64, Named)>);

impl Album {
    /// 放到 `t` 秒时是第几首。
    pub fn at(&self, t: f64) -> Option<usize> {
        // 正好落在开头的那一帧上，也算进了这一首。
        self.0.partition_point(|s| s.0 <= t + 0.02).checked_sub(1)
    }

    /// 第 `i` 首的头和尾；最后一首到文件末尾 `end`。
    pub fn span(&self, i: usize, end: f64) -> Option<(f64, f64)> {
        let to = self.0.get(i + 1).map_or(end, |s| s.0);
        Some((self.0.get(i)?.0, to))
    }
}

/// 打开的 .cue 指着哪些音乐文件。
pub struct Opened {
    pub found: Vec<PathBuf>,
    /// 找不到的，照它写的名字。
    pub lost: Vec<String>,
}

pub fn is(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue"))
}

fn read(p: &Path) -> Option<Sheet> {
    sheet(p).filter(|s| !s.tracks.is_empty())
}

fn sheet(p: &Path) -> Option<Sheet> {
    let m = p.metadata().ok()?;
    if !m.is_file() || m.len() > LARGEST {
        return None;
    }
    let text = ariadne_read::text_of(std::fs::read(p).ok()?)?;
    Some(Sheet::parse(&text))
}

/// 它说明的光盘映像，和它在同一个文件夹里。
pub fn image(p: &Path) -> Option<PathBuf> {
    let name = sheet(p)?.files.into_iter().next()?;
    Some(p.with_file_name(base(&name))).filter(|p| p.is_file())
}

/// 它写的文件名，不要前面的文件夹：多半是制作时那台电脑上的。
fn base(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |x| x.0)
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// 音乐文件 `song` 在这张单子里的那几首。`own`：这张单子就是跟着它起名的。
fn of(sheet: &Sheet, song: &Path, own: bool) -> Option<Album> {
    let name = files::name(song);
    let named = |f: &dyn Fn(&str) -> bool| sheet.files.iter().position(|n| f(base(n)));
    let file = named(&|n| same(n, &name))
        // 写着 .wav，后来压成了别的格式。
        .or_else(|| named(&|n| same(stem(n), stem(&name))))
        .or_else(|| (own && sheet.files.len() <= 1).then_some(0))?;
    album(sheet, file)
}

fn album(sheet: &Sheet, file: usize) -> Option<Album> {
    let either = |a: &str, b: &str| if a.is_empty() { b } else { a }.to_owned();
    let song = |t: Track| {
        let named = Named {
            title: either(&t.title, &tf!("第 {n} 首", n = t.number)),
            artist: either(&t.performer, &sheet.performer),
            album: sheet.title.clone(),
        };
        (t.start_us as f64 / 1e6, named)
    };
    let all: Vec<_> = sheet.of_file(file).into_iter().map(song).collect();
    (!all.is_empty()).then_some(Album(all))
}

/// 标签里写着的。
pub fn within(sheet: &Sheet) -> Option<Album> {
    album(sheet, 0)
}

/// 音乐文件旁边的 .cue。`own` 是用户打开的那一个。
pub fn beside(song: &Path, own: Option<&Path>) -> Option<Album> {
    let mut whole = song.file_name()?.to_owned();
    whole.push(".cue");
    let near = [song.with_extension("cue"), song.with_file_name(whole)];
    let own = own.map(Path::to_path_buf);
    let mut tried = own.into_iter().chain(near.iter().cloned());
    if let Some(a) = tried.find_map(|p| of(&read(&p)?, song, true)) {
        return Some(a);
    }
    // 起了别的名字，里面写着这个文件。
    std::fs::read_dir(song.parent()?)
        .ok()?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| is(p) && !near.contains(p))
        .take(MOST)
        .find_map(|p| of(&read(&p)?, song, false))
}

/// 没有标签的那几个，照打开的 `cue` 上写的叫：一首一个文件的才有名字。
pub fn names(cue: &Path, songs: &[PathBuf]) -> Vec<Option<Named>> {
    let sheet = read(cue).filter(|s| s.files.len() > 1);
    let one = |p: &PathBuf| {
        let mut a = of(sheet.as_ref()?, p, false)?.0;
        (a.len() == 1).then(|| a.pop())?.map(|s| s.1)
    };
    songs.iter().map(one).collect()
}

/// 打开 `cue`：它指着的音乐文件。读不出来，或者里面没有，就是 `None`。
pub fn opened(cue: &Path) -> Option<Opened> {
    let sheet = read(cue).filter(|s| !s.files.is_empty())?;
    let one = sheet.files.len() == 1;
    let mut out = Opened {
        found: Vec::new(),
        lost: Vec::new(),
    };
    for name in &sheet.files {
        match find(cue, name, one) {
            Some(p) if out.found.contains(&p) => {}
            Some(p) => out.found.push(p),
            None => out.lost.push(base(name).to_owned()),
        }
    }
    Some(out)
}

fn find(cue: &Path, name: &str, one: bool) -> Option<PathBuf> {
    let folder = cue.parent()?;
    // 只在它自己的文件夹里找，别的地方写了也不去。
    let inside = Path::new(name);
    let plain = inside
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    let there = plain.then(|| folder.join(inside));
    let there = there.into_iter().chain([folder.join(base(name))]);
    if let Some(p) = there
        .into_iter()
        .find(|p| files::is_sound(p) && p.is_file())
    {
        return Some(p);
    }
    let own = cue.file_stem()?.to_string_lossy().into_owned();
    let (mut first, mut second) = (None, None);
    for e in std::fs::read_dir(folder).ok()?.flatten() {
        let p = e.path();
        if !files::is_sound(&p) {
            continue;
        }
        let n = p.file_stem().map(|s| s.to_string_lossy().into_owned());
        let n = n.unwrap_or_default();
        if same(&n, stem(base(name))) {
            first.get_or_insert(p);
        } else if one && same(&n, &own) {
            second.get_or_insert(p);
        }
    }
    first.or(second)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, all: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ariadne-cue-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for (n, text) in all {
            std::fs::write(d.join(n), text).unwrap();
        }
        d
    }

    const TWO: &str = "PERFORMER \"乐队\"\nTITLE \"唱片\"\nFILE \"CDImage.wav\" WAVE\n\
        TRACK 01 AUDIO\nTITLE \"一\"\nINDEX 01 00:00:00\n\
        TRACK 02 AUDIO\nPERFORMER \"客人\"\nINDEX 01 01:00:00";

    #[test]
    fn a_disc_beside_its_sheet() {
        let d = folder("beside", &[("整轨.flac", ""), ("整轨.cue", TWO)]);
        let a = beside(&d.join("整轨.flac"), None).unwrap();
        let got: Vec<_> =
            a.0.iter()
                .map(|(t, n)| (*t, n.title.as_str(), n.artist.as_str(), n.album.as_str()))
                .collect();
        assert_eq!(got[0], (0.0, "一", "乐队", "唱片"));
        assert_eq!((got[1].0, got[1].2), (60.0, "客人"));
        assert!(got[1].1.contains('2'));
        assert_eq!(
            (a.at(0.0), a.at(59.0), a.at(59.99)),
            (Some(0), Some(0), Some(1))
        );
        assert_eq!(a.span(0, 100.0), Some((0.0, 60.0)));
        assert_eq!(a.span(1, 100.0), Some((60.0, 100.0)));
        // 旁边的另一首歌不归它管。
        std::fs::write(d.join("别的.mp3"), "").unwrap();
        assert!(beside(&d.join("别的.mp3"), None).is_none());
        // 单子写的是 .wav，跟着它自己的名字找到了压缩过的。
        let o = opened(&d.join("整轨.cue")).unwrap();
        assert_eq!(o.found, [d.join("整轨.flac")]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_sheet_with_another_name() {
        let d = folder("other", &[("cdimage.ape", ""), ("album.cue", TWO)]);
        assert_eq!(beside(&d.join("cdimage.ape"), None).unwrap().0.len(), 2);
        let o = opened(&d.join("album.cue")).unwrap();
        assert_eq!(o.found, [d.join("cdimage.ape")]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_for_each_song() {
        let text = "PERFORMER 乐队\nFILE \"01.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"一\"\n\
            INDEX 01 00:00:00\nFILE \"02.wav\" WAVE\nTRACK 02 AUDIO\nTITLE \"二\"\n\
            INDEX 01 00:00:00";
        let d = folder(
            "each",
            &[("碟.cue", text), ("01.flac", ""), ("02.flac", "")],
        );
        let songs = [d.join("02.flac"), d.join("03.flac")];
        let n = names(&d.join("碟.cue"), &songs);
        assert_eq!(n[0].as_ref().map(|n| n.title.as_str()), Some("二"));
        assert!(n[1].is_none());
        assert_eq!(opened(&d.join("碟.cue")).unwrap().found.len(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn sheets_that_lead_nowhere() {
        let far = "FILE \"\\\\server\\share\\a.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n\
            FILE \"..\\b.flac\" WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00";
        let d = folder(
            "lost",
            &[("远.cue", far), ("b.flac", ""), ("空.cue", "不是")],
        );
        let o = opened(&d.join("远.cue")).unwrap();
        assert_eq!(
            (o.found, o.lost),
            (vec![d.join("b.flac")], vec!["a.wav".to_owned()])
        );
        assert!(opened(&d.join("空.cue")).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }
}
