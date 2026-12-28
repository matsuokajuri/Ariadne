//! OneNote 的分区（`.one`）；打开笔记本的目录（`.onetoc2`）时，旁边的分区一起读，排成一份。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{DecodeError, Result, Session};
use specular_onenote::{Entry, Error, Missing, Notes};

use super::sheaf::{Lacks, Press, Sheaf, Sheet};

/// 一次最多读多少字节的分区、几层分区组。
const MOST: u64 = 1 << 30;
const DEEPEST: u8 = 6;

/// 笔记本里的一个分区，或者一组分区的名字。
struct Section {
    name: String,
    depth: u8,
    data: Option<Vec<u8>>,
}

#[derive(Default)]
struct Notebook {
    sections: Vec<Section>,
    /// 目录里有、文件夹里没有的。
    absent: Vec<String>,
    /// 太多了，没有读的。
    left: usize,
    size: u64,
    /// 目录本身坏了几处。
    damaged: u32,
    /// 已经收进来的；同一个分区、分区组列了几次也只算一次。
    seen: HashSet<PathBuf>,
}

/// 不是 OneNote 的文件返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    match specular_onenote::open(b) {
        Err(Error::NotOneNote) => None,
        Err(Error::Unsupported) if crate::extension(source.path()) == "onetoc2" => {
            Some(notebook(source))
        }
        Err(e) => Some(Err(why(e))),
        Ok(notes) => {
            let press = Press::start();
            let mut sheaf = Sheaf {
                css: notes.css,
                grow: true,
                ..Sheaf::default()
            };
            let mut lost = Lost::default();
            lost.add(&notes, "");
            fill(&mut sheaf, &notes, 0);
            Some(press.bind(source, sheaf, lost.told()))
        }
    }
}

fn why(e: Error) -> DecodeError {
    match e {
        Error::Encrypted => crate::told(t!("分区受密码保护，不支持显示")),
        Error::Unsupported => crate::told(t!("不支持 OneNote 2003 及更早版本的文件")),
        e => DecodeError::Malformed(e.to_string()),
    }
}

/// 笔记本：照目录的顺序，一个个分区接着排。
fn notebook(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let toc = specular_onenote::contents(source.bytes()).map_err(why)?;
    let folder = source.path().parent().unwrap_or(Path::new(""));
    let mut all = Notebook {
        damaged: toc.damaged + u32::from(toc.truncated),
        ..Notebook::default()
    };
    all.gather(folder, &toc.entries, 0);
    let mut lost = Lost {
        damaged: all.damaged,
        absent: all.absent,
        left: all.left,
        ..Lost::default()
    };
    let press = Press::start();
    let read: Vec<(&Section, Option<Notes<'_>>)> = all
        .sections
        .iter()
        .map(|s| {
            let notes = s.data.as_deref().map(specular_onenote::open);
            let notes = notes.and_then(|r| match r {
                Ok(n) => Some(n),
                Err(Error::Encrypted) => {
                    lost.locked.push(s.name.clone());
                    None
                }
                Err(_) => {
                    lost.unread.push(s.name.clone());
                    None
                }
            });
            (s, notes)
        })
        .collect();
    let mut sheaf = Sheaf {
        grow: true,
        ..Sheaf::default()
    };
    let mut group: Vec<(String, u8)> = Vec::new();
    for (s, notes) in &read {
        let Some(notes) = notes else {
            if s.data.is_none() {
                group.push((s.name.clone(), s.depth));
            }
            continue;
        };
        sheaf.css = notes.css;
        lost.add(notes, &s.name);
        let first = sheaf.sheets.len();
        fill(&mut sheaf, notes, s.depth + 1);
        // 分区和分区组没有自己的一页：记在它们的第一页上。
        if let Some(p) = sheaf.sheets.get_mut(first) {
            p.over = std::mem::take(&mut group);
            p.over.push((s.name.clone(), s.depth));
        }
    }
    let told = lost.told();
    if sheaf.sheets.is_empty() {
        return Err(crate::told(if told.told.is_empty() {
            t!("笔记本不包含任何页面").to_owned()
        } else {
            ariadne_lang::clauses(&told.told)
        }));
    }
    press.bind(source, sheaf, told)
}

impl Notebook {
    fn gather(&mut self, folder: &Path, entries: &[Entry], depth: u8) {
        for e in entries {
            // 名字里不能带着文件夹：只在笔记本自己的文件夹里找。
            if e.name.contains(['/', '\\', ':']) || matches!(e.name.as_str(), "" | "." | "..") {
                self.damaged += 1;
                continue;
            }
            let path = folder.join(&e.name);
            if !self.seen.insert(path.clone()) {
                continue;
            }
            if e.is_section {
                self.section(&path, depth);
            } else {
                let toc = toc_in(&path).and_then(|p| std::fs::read(p).ok());
                let toc = toc.and_then(|b| specular_onenote::contents(&b).ok());
                match toc.filter(|_| depth < DEEPEST) {
                    Some(t) => {
                        self.sections.push(Section {
                            name: e.name.clone(),
                            depth,
                            data: None,
                        });
                        self.gather(&path, &t.entries, depth + 1);
                    }
                    None => self.absent.push(e.name.clone()),
                }
            }
        }
    }

    fn section(&mut self, path: &Path, depth: u8) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let Ok(size) = std::fs::metadata(path).map(|m| m.len()) else {
            self.absent.push(name.into_owned());
            return;
        };
        if self.size + size > MOST {
            self.left += 1;
            return;
        }
        match std::fs::read(path) {
            Ok(b) => {
                self.size += size;
                self.sections.push(Section {
                    name: name.into_owned(),
                    depth,
                    data: Some(b),
                });
            }
            Err(_) => self.absent.push(name.into_owned()),
        }
    }
}

/// 分区组的目录，哪种语言的 OneNote 都用这个扩展名。
fn toc_in(folder: &Path) -> Option<PathBuf> {
    let all = std::fs::read_dir(folder).ok()?;
    let mut all = all.filter_map(|e| Some(e.ok()?.path()));
    all.find(|p| crate::extension(p) == "onetoc2")
}

fn fill<'a>(sheaf: &mut Sheaf<'a>, notes: &Notes<'a>, depth: u8) {
    let first = sheaf.pictures.len();
    sheaf.pictures.extend(notes.pictures.iter().map(|p| p.data));
    for p in &notes.pages {
        let title = match p.title.trim() {
            "" => t!("无标题页").to_owned(),
            t => short(t),
        };
        sheaf.sheets.push(Sheet {
            title,
            depth: depth + (p.level.clamp(1, 3) - 1) as u8,
            over: Vec::new(),
            html: renumbered(&p.html, first),
            size: p.size,
        });
    }
}

/// 没有写标题的页，OneNote 拿第一段的全文当标题，写在目录里太长。
fn short(title: &str) -> String {
    const MOST: usize = 80;
    let Some((end, _)) = title.char_indices().nth(MOST) else {
        return title.to_owned();
    };
    let head = &title[..end];
    // 不切断单词；没有空格的文字就在这里断。
    let at = head.rfind(' ').filter(|at| *at * 2 > end).unwrap_or(end);
    format!("{}…", head[..at].trim_end())
}

/// 几个分区的图片放在一起，编号往后挪。
fn renumbered(html: &str, first: usize) -> String {
    const MARK: &str = "src=\"pic:";
    if first == 0 {
        return html.to_owned();
    }
    let mut parts = html.split(MARK);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for p in parts {
        out.push_str(MARK);
        let digits = p.bytes().take_while(u8::is_ascii_digit).count();
        let n: usize = p[..digits].parse().unwrap_or(0);
        out.push_str(&(n + first).to_string());
        out.push_str(&p[digits..]);
    }
    out
}

/// 没显示出来的，几个分区加在一起。
#[derive(Default)]
struct Lost {
    missing: Missing,
    truncated: Vec<String>,
    cut: bool,
    absent: Vec<String>,
    locked: Vec<String>,
    unread: Vec<String>,
    left: usize,
    damaged: u32,
}

impl Lost {
    fn add(&mut self, notes: &Notes<'_>, name: &str) {
        let (m, n) = (&mut self.missing, &notes.missing);
        m.conflicts += n.conflicts;
        m.deleted += n.deleted;
        m.pages.extend(n.pages.iter().cloned());
        m.files.extend(n.files.iter().cloned());
        m.recordings.extend(n.recordings.iter().cloned());
        m.frames.extend(n.frames.iter().cloned());
        m.pictures += n.pictures;
        m.outside += n.outside;
        for u in &n.unknown {
            if !m.unknown.contains(u) {
                m.unknown.push(*u);
            }
        }
        self.damaged += n.damaged;
        if notes.truncated {
            self.cut = true;
            if !name.is_empty() {
                self.truncated.push(name.to_owned());
            }
        }
    }

    fn told(self) -> Lacks {
        use ariadne_lang::list;
        let m = self.missing;
        let mut told = Vec::new();
        let mut say = |on: bool, what: &dyn Fn() -> String| {
            if on {
                told.push(what());
            }
        };
        say(self.cut && self.truncated.is_empty(), &|| {
            t!("文件不完整，末尾数据缺失").into()
        });
        say(!self.truncated.is_empty(), &|| {
            tf!(
                "以下分区不完整，末尾数据缺失：{names}",
                names = list(&self.truncated)
            )
        });
        say(!self.absent.is_empty(), &|| {
            tf!("未找到以下分区：{names}", names = list(&self.absent))
        });
        say(!self.locked.is_empty(), &|| {
            tf!(
                "以下分区受密码保护，未显示：{names}",
                names = list(&self.locked)
            )
        });
        say(!self.unread.is_empty(), &|| {
            tf!("以下分区无法读取：{names}", names = list(&self.unread))
        });
        say(self.left > 0, &|| {
            tf!("笔记本过大，{n} 个分区未显示", n = self.left)
        });
        // 有的缺页连名字也没有。
        let named = m.pages.iter().all(|p| !p.trim().is_empty());
        say(!m.pages.is_empty() && named, &|| {
            tf!("以下页面的数据缺失：{names}", names = list(&m.pages))
        });
        say(!named, &|| tf!("{n} 个页面的数据缺失", n = m.pages.len()));
        say(m.deleted > 0, &|| {
            tf!("回收站中的 {n} 个页面未显示", n = m.deleted)
        });
        say(m.conflicts > 0, &|| {
            tf!("{n} 个冲突页面未显示", n = m.conflicts)
        });
        say(!m.files.is_empty(), &|| {
            tf!("{n} 个附件仅显示名称", n = m.files.len())
        });
        say(!m.recordings.is_empty(), &|| {
            tf!("{n} 段录音或录像仅显示名称", n = m.recordings.len())
        });
        say(!m.frames.is_empty(), &|| {
            tf!("{n} 个嵌入的在线内容未加载", n = m.frames.len())
        });
        say(m.outside > 0, &|| {
            tf!("{n} 个存放在其他文件中的对象未显示", n = m.outside)
        });
        say(!m.unknown.is_empty(), &|| {
            tf!("{n} 种对象不支持显示", n = m.unknown.len())
        });
        say(self.damaged > 0, &|| {
            tf!("已跳过 {n} 处损坏的数据", n = self.damaged)
        });
        Lacks {
            pictures: m.pictures as usize,
            told,
            over: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_of_the_next_section_move_on() {
        let html = "<img src=\"pic:0\" alt=\"\"><p>pic:1</p><img src=\"pic:12\">";
        assert_eq!(renumbered(html, 0), html);
        assert_eq!(
            renumbered(html, 5),
            "<img src=\"pic:5\" alt=\"\"><p>pic:1</p><img src=\"pic:17\">"
        );
    }
}
