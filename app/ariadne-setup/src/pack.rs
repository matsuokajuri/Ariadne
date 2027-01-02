//! 安装程序后面跟着的那一包文件。
//!
//! ```text
//! 安装程序本身，补零到 8 的倍数
//! 压好的内容（xz），所有文件一个接一个，再补零到 8 的倍数
//! 单子（JSON）：版本，每个文件的名字和大小，再补空格到 8 的倍数
//! 尾巴：单子多长、内容多长、记号
//! ```
//!
//! 数字签名附在文件最后面，位置写在程序文件的头里；找尾巴时让开它，所以先打包、后签名。

use std::fs;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

const MARK: [u8; 16] = *b"Ariadne package1";
const TAIL: u64 = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct List {
    /// 里面的 Ariadne 是哪一版。
    pub version: String,
    pub files: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    pub size: u64,
}

impl List {
    /// 装好以后一共多大。
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// 只是一个文件名，不会跑到别的文件夹里去。
pub fn plain(name: &str) -> bool {
    let odd = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
    !name.is_empty() && !name.contains(odd) && !name.starts_with('.') && !name.ends_with(['.', ' '])
}

fn broken() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

/// 打开着的一包。
pub struct Package {
    file: fs::File,
    /// 内容从哪里起，多长；前面的就是安装程序本身。
    at: u64,
    len: u64,
    pub list: List,
}

impl Package {
    /// 后面没有跟着东西，是 `None`；跟着的不完整、不对，是错。
    pub fn open(p: &Path) -> io::Result<Option<Package>> {
        let mut file = fs::File::open(p)?;
        let end = end(&mut file)?;
        let Some(tail) = end.checked_sub(TAIL) else {
            return Ok(None);
        };
        file.seek(SeekFrom::Start(tail))?;
        let mut b = [0; TAIL as usize];
        file.read_exact(&mut b)?;
        if b[16..] != MARK {
            return Ok(None);
        }
        let number = |at: usize| u64::from_le_bytes(std::array::from_fn(|i| b[at + i]));
        let (list, len) = (number(0), number(8));
        // 单子只有几百个字节，说自己很大的是坏了。
        let from = tail.checked_sub(list).filter(|_| list < 1 << 20);
        let from = from.ok_or_else(broken)?;
        let at = from.checked_sub(len).ok_or_else(broken)?;
        file.seek(SeekFrom::Start(from))?;
        let mut text = vec![0; list as usize];
        file.read_exact(&mut text)?;
        let list: List = serde_json::from_slice(&text)?;
        if list.files.is_empty() || !list.files.iter().all(|f| plain(&f.name)) {
            return Err(broken());
        }
        Ok(Some(Package {
            file,
            at,
            len,
            list,
        }))
    }

    /// 全部解到一个文件夹里。`tell` 随时知道写了多少字节，它说不要了就停下，返回“中断”。
    pub fn unpack(&self, to: &Path, mut tell: impl FnMut(u64) -> bool) -> io::Result<()> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(self.at))?;
        let data = BufReader::with_capacity(1 << 20, file.take(self.len));
        let mut data = lzma_rust2::XzReader::new(data, false);
        let mut buffer = vec![0; 1 << 20];
        let mut done = 0;
        for f in &self.list.files {
            let mut out = fs::File::create_new(to.join(&f.name))?;
            // 先占好地方，装到一半才发现磁盘满了的事就少一些。
            out.set_len(f.size)?;
            let mut left = f.size;
            while left > 0 {
                let most = buffer
                    .len()
                    .min(usize::try_from(left).unwrap_or(usize::MAX));
                let n = match data.read(&mut buffer[..most]) {
                    Ok(0) => return Err(broken()),
                    Ok(n) => n,
                    Err(e) => return Err(worse(e)),
                };
                out.write_all(&buffer[..n])?;
                left -= n as u64;
                done += n as u64;
                if !tell(done) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
            }
            out.sync_data()?;
        }
        // 读到头才会核对校验值。
        match data.read(&mut buffer) {
            Ok(0) => Ok(()),
            Ok(_) => Err(broken()),
            Err(e) => Err(worse(e)),
        }
    }

    /// 安装程序本身，不连后面跟着的：装好以后当卸载程序用。
    pub fn stub(&self, to: &Path) -> io::Result<()> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(0))?;
        let mut out = fs::File::create(to)?;
        let n = io::copy(&mut file.take(self.at), &mut out)?;
        if n != self.at {
            return Err(broken());
        }
        out.sync_data()
    }
}

/// 解不开，不管解压的那一层怎么说，都是内容坏了；读文件自己的错照原样。
fn worse(e: io::Error) -> io::Error {
    match e.raw_os_error() {
        Some(_) => e,
        None => broken(),
    }
}

/// 去掉签名以后，文件到哪里为止。
fn end(f: &mut fs::File) -> io::Result<u64> {
    let whole = f.seek(SeekFrom::End(0))?;
    let signed = signature(f).ok().flatten();
    Ok(signed.filter(|at| *at < whole).unwrap_or(whole))
}

/// 签名从哪里开始：PE 文件头里第五个目录，唯一一个记着文件位置的。
fn signature(f: &mut fs::File) -> io::Result<Option<u64>> {
    let mut read = |at: u64| {
        let mut b = [0; 4];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut b)?;
        io::Result::Ok(u32::from_le_bytes(b))
    };
    let head = u64::from(read(0x3c)?);
    // 64 位的程序，目录从可选头的第 112 个字节起。
    if read(head)? != 0x4550 || read(head + 24)? & 0xffff != 0x20b {
        return Ok(None);
    }
    let at = read(head + 24 + 112 + 4 * 8)?;
    Ok((at != 0).then_some(at.into()))
}

/// 打包：`stub` 后面跟上这些文件，写成 `to`。`level` 是 0 到 9。
///
/// 安装程序自己用不到，只有 `ariadne-pack` 用。
#[allow(dead_code)]
pub fn pack(
    stub: &Path,
    files: &[&Path],
    version: &str,
    level: u32,
    to: &Path,
) -> io::Result<List> {
    let mut out = io::BufWriter::new(fs::File::create(to)?);
    let mut at = io::copy(&mut fs::File::open(stub)?, &mut out)?;
    let fill = |out: &mut dyn Write, at: &mut u64, with: u8| {
        let short = at.next_multiple_of(8) - *at;
        *at += short;
        out.write_all(&vec![with; short as usize])
    };
    fill(&mut out, &mut at, 0)?;
    let from = at;
    let mut how = lzma_rust2::XzOptions::with_preset(level);
    // 程序代码里的跳转先换成绝对地址，能多压下去一些。
    how.prepend_pre_filter(lzma_rust2::FilterType::BcjX86, 0);
    let mut list = List {
        version: version.into(),
        files: Vec::new(),
    };
    let mut data = lzma_rust2::XzWriter::new(Counted(out, 0), how)?;
    for p in files {
        let name = p.file_name().and_then(|n| n.to_str()).ok_or_else(broken)?;
        if !plain(name) {
            return Err(broken());
        }
        let size = io::copy(&mut fs::File::open(p)?, &mut data)?;
        list.files.push(Item {
            name: name.into(),
            size,
        });
    }
    let Counted(mut out, len) = data.finish()?;
    at = from + len;
    fill(&mut out, &mut at, 0)?;
    let len = at - from;
    let mut text = serde_json::to_vec(&list)?;
    text.resize(text.len().next_multiple_of(8), b' ');
    out.write_all(&text)?;
    out.write_all(&(text.len() as u64).to_le_bytes())?;
    out.write_all(&len.to_le_bytes())?;
    out.write_all(&MARK)?;
    out.into_inner()?.sync_all()?;
    Ok(list)
}

/// 数着写了多少。
struct Counted<W>(W, u64);

impl<W: Write> Write for Counted<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.0.write(b)?;
        self.1 += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_names_get_in() {
        for n in ["ariadne.exe", "LICENSE-MIT", "说明.txt"] {
            assert!(plain(n), "{n}");
        }
        for n in [
            "", "..", "a/b", r"..\a", "C:x", "a.exe:x", "a.", "a ", "a\0", ".hidden",
        ] {
            assert!(!plain(n), "{n:?}");
        }
    }

    #[test]
    fn a_signature_at_the_end_is_stepped_over() {
        let dir = std::env::temp_dir().join(format!("ariadne-pack-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // 只有用得到的那几个数的程序文件头。
        let mut exe = vec![0u8; 400];
        exe[0x3c] = 0x80;
        exe[0x80..0x84].copy_from_slice(b"PE\0\0");
        exe[0x98..0x9a].copy_from_slice(&[0x0b, 0x02]);
        let (stub, file, to) = (dir.join("stub"), dir.join("a.txt"), dir.join("setup"));
        fs::write(&stub, &exe).unwrap();
        fs::write(&file, "some words").unwrap();
        let list = pack(&stub, &[&file], "1.2.3", 1, &to).unwrap();
        assert_eq!(Package::open(&to).unwrap().unwrap().list, list);
        let mut b = fs::read(&to).unwrap();
        // 签名要从 8 的倍数开始，打好的包正好是，中间不用补。
        assert_eq!(b.len() % 8, 0);
        let at = (b.len() as u32).to_le_bytes();
        b[0x98 + 112 + 32..][..4].copy_from_slice(&at);
        b.extend([0xaa; 120]);
        fs::write(&to, &b).unwrap();
        assert_eq!(Package::open(&to).unwrap().unwrap().list, list);
        assert!(Package::open(&stub).unwrap().is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
