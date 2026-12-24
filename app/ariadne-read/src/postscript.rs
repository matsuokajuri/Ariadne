//! PostScript（EPS、PS、老版本的 AI）：让 Ghostscript 在后台画成 PDF 再显示。
//!
//! 这种文件是一段程序，得跑起来才知道画了什么。所以单独开一个进程：没有窗口，
//! 看不到别的文件，内存和时间都有上限，用完就删。

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use specular_core::{CancelToken, Source};
use specular_decode::{DecodeError, DecodeRequest, Format, Session};

use crate::scratch::{NO_WINDOW, Scratch, closing};

/// Ghostscript 的程序，和 Ariadne 放在一起。
const EXE: &str = "gswin64c.exe";
/// 一个文件最多画多久。
const PATIENCE: Duration = Duration::from_secs(90);
/// 最多用多少内存。
const MEMORY: usize = 4 << 30;
/// DOS 版 EPS 的开头：后面是一张目录，写着程序和预览图各在哪里。
const DOS: &[u8] = &[0xC5, 0xD0, 0xD3, 0xC6];
/// 打印机的“换语言”记号；“打印到文件”得到的 .ps 常被它包着。
const ESCAPE: &[u8] = b"\x1b%-12345X";

/// 文件里的 PostScript 程序；不是 PostScript 的返回 `None`。
fn program(b: &[u8]) -> Option<&[u8]> {
    let mut b = b;
    if b.starts_with(DOS) {
        let at = |k: usize| Some(u32::from_le_bytes(b.get(k..k + 4)?.try_into().ok()?) as usize);
        let from = at(4)?;
        b = b.get(from..from.saturating_add(at(8)?).min(b.len()))?;
    } else if b.starts_with(ESCAPE) {
        let head = &b[..b.len().min(8192)];
        b = &b[head.windows(4).position(|w| w == b"%!PS")?..];
        let end = b.windows(ESCAPE.len()).position(|w| w == ESCAPE);
        b = &b[..end.unwrap_or(b.len())];
    }
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let skip = b
        .iter()
        .position(|c| !matches!(c, 4 | b' ' | b'\r' | b'\n' | b'\t'))?;
    let b = &b[skip..];
    let font = [&b"%!PS-AdobeFont"[..], b"%!FontType"];
    (b.starts_with(b"%!") && !font.iter().any(|f| b.starts_with(f))).then_some(b)
}

/// Ghostscript 在哪里：先看 Ariadne 旁边，再看电脑上装没装（太老的有安全漏洞，不用）。
fn find() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let mut dir = me.parent()?;
    if dir.ends_with("deps") || dir.ends_with("examples") {
        dir = dir.parent()?;
    }
    let beside = dir.join(EXE);
    if beside.is_file() {
        return Some(beside);
    }
    let all = std::fs::read_dir(Path::new(&std::env::var_os("ProgramFiles")?).join("gs")).ok()?;
    all.flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let version: Vec<u32> = name
                .strip_prefix("gs")?
                .split('.')
                .map(|n| n.parse().ok())
                .collect::<Option<_>>()?;
            let exe = e.path().join("bin").join(EXE);
            (version >= vec![10, 4] && exe.is_file()).then_some((version, exe))
        })
        .max()
        .map(|(_, exe)| exe)
}

/// 画好了但有话要说的：哪份 PDF、什么话。
static NOTES: Mutex<Vec<(Weak<Source>, String)>> = Mutex::new(Vec::new());

/// 这份 PDF 是从 PostScript 来的，而且缺了东西：缺什么。
pub fn note(s: &dyn Session) -> Option<String> {
    let of = Arc::as_ptr(s.source());
    let notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, what) = notes.iter().find(|(w, _)| w.as_ptr() == of)?;
    Some(what.clone())
}

/// 扩展名是 .ps、.eps，开头只有注释、没写 `%!` 的，也是。
fn plain(source: &Source) -> Option<&[u8]> {
    let b = source.bytes();
    let named = matches!(crate::extension(source.path()).as_str(), "ps" | "eps");
    (named && b.starts_with(b"%") && !b.starts_with(b"%PDF")).then_some(b)
}

pub fn is_postscript(source: &Source) -> bool {
    program(source.bytes()).or_else(|| plain(source)).is_some()
}

pub fn open(source: &Arc<Source>) -> Option<specular_decode::Result<Arc<dyn Session>>> {
    let ps = program(source.bytes()).or_else(|| plain(source))?;
    let done = match find() {
        Some(exe) => run(&exe, source, ps),
        None => Err(format!(
            "这是 PostScript 文件，要靠 Ghostscript 来画，可是 Ariadne 旁边没有 {EXE}，电脑上也没装"
        )),
    };
    Some(done.or_else(|why| {
        // 画不出来，但文件自带预览图：先看预览，同时说清楚。
        let preview = crate::registry().open_as(Arc::clone(source), Format::Eps);
        match preview {
            Ok(s) => {
                remember(s.source(), format!("只是文件自带的预览图（{why}）"));
                Ok(s)
            }
            Err(_) => Err(DecodeError::Unsupported(format!("打不开：{why}"))),
        }
    }))
}

fn remember(source: &Arc<Source>, what: String) {
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    notes.retain(|(w, _)| w.strong_count() > 0);
    notes.push((Arc::downgrade(source), what));
}

fn run(exe: &Path, source: &Arc<Source>, ps: &[u8]) -> Result<Arc<dyn Session>, String> {
    let done = draw(exe, &Plan::of(ps, crate::extension(source.path()) == "ai"))?;
    if let (Some(0), Some(w)) = (done.pages, &done.wrong) {
        return Err(w.clone());
    }
    let pdf = Arc::new(Source::from_vec(
        source.path().with_extension("pdf"),
        done.pdf,
    ));
    let s = crate::registry()
        .open_as(Arc::clone(&pdf), Format::Pdf)
        .map_err(|e| format!("画出来的结果读不了：{e}"))?;
    // 有的文件画完不说“出这一页”，画的东西照样在；可是也可能真的什么都没画。
    if done.pages == Some(0) && empty(&*s) {
        return Err("里面什么也没画".into());
    }
    let mut say = Vec::new();
    if let Some(w) = done.wrong {
        say.push(format!("后面的没画出来：{w}"));
    }
    if !done.fonts.is_empty() {
        let more = if done.fonts.len() > 3 { " 等" } else { "" };
        let some = done.fonts[..done.fonts.len().min(3)].join("、");
        say.push(format!("缺字体 {some}{more}，用相近的代替"));
    }
    if !say.is_empty() {
        remember(&pdf, say.join("；"));
    }
    Ok(s)
}

/// 整页一个颜色。
fn empty(s: &dyn Session) -> bool {
    let small = DecodeRequest {
        scale: s.info().scales.last().copied().unwrap_or(1),
        region: None,
        parallel: true,
        prepare_regions: false,
    };
    let Ok(r) = s.decode(&small, &CancelToken::default()) else {
        return false;
    };
    crate::pixels::to_rgba(r, s.info().orientation)
        .is_ok_and(|p| p.data.chunks_exact(4).all(|c| *c == p.data[..4]))
}

/// 怎么画：交给 Ghostscript 的程序和页面大小。
struct Plan {
    ps: Vec<u8>,
    /// 文件自己没定纸张时用多大的，点。
    paper: Option<(f64, f64)>,
    /// 横着放的纸，内容竖着写：转过来看。
    turned: bool,
}

/// 开头的说明里 `%%名字: 内容` 的内容。
fn comment<'a>(lines: &[&'a str], name: &str) -> Option<&'a str> {
    let hit = |l: &&'a str| l.strip_prefix("%%")?.strip_prefix(name)?.strip_prefix(':');
    lines.iter().find_map(hit).map(str::trim)
}

fn numbers(s: &str) -> Vec<f64> {
    let all: Option<Vec<f64>> = s.split_whitespace().map(|n| n.parse().ok()).collect();
    all.unwrap_or_default()
}

/// 按行拆开；这种文件的换行三种都有。
fn lines(b: &[u8]) -> Vec<&str> {
    b.split(|c| matches!(c, b'\r' | b'\n'))
        .filter_map(|l| std::str::from_utf8(l).ok())
        .collect()
}

impl Plan {
    fn of(ps: &[u8], ai: bool) -> Plan {
        let head = lines(&ps[..ps.len().min(1 << 16)]);
        let end = head
            .iter()
            .position(|l| !l.is_empty() && !l.starts_with('%') || l.starts_with("%%EndComments"));
        let head = &head[..end.unwrap_or(head.len())];
        let ai = ai
            || comment(head, "Creator").is_some_and(|c| c.contains("Adobe Illustrator"))
                && comment(head, "Pages").is_none();
        let mut plan = Plan {
            ps: ps.to_vec(),
            paper: None,
            turned: false,
        };
        let first = head.first().copied().unwrap_or_default();
        let late = |name| {
            // 写着 (atend) 的，真的数在文件末尾。
            let v = numbers(comment(head, name)?);
            if v.len() == 4 {
                return Some((v, false));
            }
            let tail = lines(&ps[ps.len().saturating_sub(1 << 16)..]);
            let last = tail.iter().rev().find_map(|l| comment(&[l], name))?;
            Some((numbers(last), true)).filter(|v| v.0.len() == 4)
        };
        let area = late("HiResBoundingBox").or_else(|| late("BoundingBox"));
        if first.contains("EPSF") || ai {
            // 老版本 AI 没写自己是 EPS，读法是一样的。
            if let Some((v, moved)) = area
                && (moved || !first.contains("EPSF"))
            {
                let whole: Vec<f64> = vec![v[0].floor(), v[1].floor(), v[2].ceil(), v[3].ceil()];
                let list = |v: &[f64]| v.iter().map(f64::to_string).collect::<Vec<_>>().join(" ");
                plan.ps = format!(
                    "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: {}\n%%HiResBoundingBox: {}\n%%EndComments\n",
                    list(&whole),
                    list(&v)
                )
                .into_bytes();
                plan.ps.extend_from_slice(&ps[first.len()..]);
            }
            return plan;
        }
        let named = |s: &str| match s.to_ascii_lowercase().as_str() {
            "a3" => Some((842.0, 1191.0)),
            "a4" => Some((595.0, 842.0)),
            "a5" => Some((420.0, 595.0)),
            "b5" => Some((516.0, 729.0)),
            "letter" => Some((612.0, 792.0)),
            "legal" => Some((612.0, 1008.0)),
            "tabloid" | "ledger" => Some((792.0, 1224.0)),
            _ => None,
        };
        let media = comment(head, "DocumentMedia").and_then(|m| {
            let mut w = m.split_whitespace().skip(1).map(|n| n.parse::<f64>().ok());
            Some((w.next()??, w.next()??)).filter(|(w, h)| *w > 1.0 && *h > 1.0)
        });
        plan.paper = media
            .or_else(|| {
                named(
                    comment(head, "DocumentPaperSizes")?
                        .split_whitespace()
                        .next()?,
                )
            })
            // 没说用什么纸，可是画的比 A4 大：海报、图纸。
            .or_else(|| {
                let (v, _) = area?;
                (v[2] > 596.0 && v[2] < 14400.0 || v[3] > 843.0 && v[3] < 14400.0)
                    .then(|| (v[2].max(1.0), v[3].max(1.0)))
            });
        plan.turned = comment(head, "Orientation").is_some_and(|o| o.starts_with("Landscape"));
        plan
    }
}

struct Drawn {
    pdf: Vec<u8>,
    /// 完整画出来几页；程序自己提前收工的不知道。
    pages: Option<u32>,
    /// 中途停下的原因。
    wrong: Option<String>,
    /// 文件要的、这台电脑上没有的字体。
    fonts: Vec<String>,
}

/// 让 Ghostscript 跑的第一段：跑文件里的程序，再说说结果。
const DRIVER: &str = "{ (in.ps) run } stopped
{ (\\nariadne-error ) print $error /errorname get =string cvs print
( ) print { $error /command get =string cvs } stopped not { print } if (\\n) print } if
(\\nariadne-pages ) print currentpagedevice /PageCount get = flush quit
";

fn draw(exe: &Path, plan: &Plan) -> Result<Drawn, String> {
    let fail = |e: std::io::Error| format!("Ghostscript 没能运行：{e}");
    let mut work = Scratch::new().map_err(fail)?;
    let at = |name: &str| work.dir.join(name);
    let (output, said) = (at("out.pdf"), at("said.txt"));
    std::fs::write(at("in.ps"), &plan.ps).map_err(fail)?;
    std::fs::write(at("go.ps"), DRIVER).map_err(fail)?;
    std::fs::write(at("cidfmap"), cjk::map(&plan.ps)).map_err(fail)?;
    let out = std::fs::File::create(&said).map_err(fail)?;
    let mut fonts = std::ffi::OsString::from("-sFONTPATH=");
    fonts.push(crate::substitute::folder());
    if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        fonts.push(";");
        fonts.push(Path::new(&d).join(r"Microsoft\Windows\Fonts"));
    }
    let mut c = Command::new(exe);
    c.args([
        // 只准读写命令行里写明的文件，不准启动别的程序。
        "-dSAFER",
        "--permit-file-read=in.ps",
        "-dBATCH",
        "-dNOPAUSE",
        "-I.",
        "-sDEVICE=pdfwrite",
        "-dEPSCrop",
        "-dCompatibilityLevel=1.7",
        // 图片原样留着，不重新压缩，也不缩小。
        "-dAutoFilterColorImages=false",
        "-dAutoFilterGrayImages=false",
        "-dColorImageFilter=/FlateEncode",
        "-dGrayImageFilter=/FlateEncode",
        "-dDownsampleColorImages=false",
        "-dDownsampleGrayImages=false",
        "-dDownsampleMonoImages=false",
        "-sOutputFile=out.pdf",
    ]);
    c.arg(if plan.turned {
        "-dAutoRotatePages=/All"
    } else {
        "-dAutoRotatePages=/None"
    });
    if let Some((w, h)) = plan.paper {
        c.arg(format!("-dDEVICEWIDTHPOINTS={w}"));
        c.arg(format!("-dDEVICEHEIGHTPOINTS={h}"));
    }
    // 别人给 Ghostscript 设的默认选项在这里不算数。
    for v in ["GS_OPTIONS", "GS_LIB", "GS_FONTPATH", "GS_DEVICE"] {
        c.env_remove(v);
    }
    let child = c
        .arg(fonts)
        .arg("go.ps")
        .current_dir(&work.dir)
        .env("TEMP", at("temp"))
        .env("TMP", at("temp"))
        .stdin(Stdio::null())
        .stdout(out.try_clone().map_err(fail)?)
        .stderr(out)
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(fail)?;
    // `Command` 还拿着输出文件，不放开就读不了、删不掉。
    drop(c);
    work.lodge(child, Some(MEMORY));
    let until = Instant::now() + PATIENCE;
    let ended = loop {
        match work.guest().map(std::process::Child::try_wait) {
            Some(Ok(None)) if closing() => {
                work.evict();
                return Err("正在退出".into());
            }
            Some(Ok(None)) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Some(Ok(Some(s))) => break s.success(),
            _ => {
                work.evict();
                return Err(format!("画了 {} 秒还没画完", PATIENCE.as_secs()));
            }
        }
    };
    let said = String::from_utf8_lossy(&std::fs::read(&said).unwrap_or_default()).into_owned();
    let told = |what: &str| said.lines().rev().find_map(|l| l.strip_prefix(what));
    let wrong = told("ariadne-error ").map(|e| {
        let (kind, at) = e.split_once(' ').unwrap_or((e, ""));
        wrong(kind, at.trim())
    });
    Ok(Drawn {
        pages: told("ariadne-pages ").and_then(|n| n.trim().parse().ok()),
        wrong: wrong.or_else(|| (!ended).then(|| "Ghostscript 中途停了，可能是内存不够".into())),
        fonts: replaced(&said),
        pdf: std::fs::read(&output).map_err(fail)?,
    })
}

/// 出了什么错。
fn wrong(kind: &str, at: &str) -> String {
    match kind {
        "undefined" => format!("文件里用了没有定义的命令 {at}"),
        "invalidfileaccess" => "文件里的程序想读写别的文件，没有准许".into(),
        "VMerror" => "内存不够".into(),
        "syntaxerror" | "ioerror" => "文件不完整，或者已损坏".into(),
        k if at.is_empty() => format!("文件里的程序出错：{k}"),
        k => format!("文件里的程序出错：{k}，在 {at}"),
    }
}

/// 换掉了哪些字体。
fn replaced(said: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in said.lines() {
        let Some((_, l)) = l.split_once("Substituting font ") else {
            continue;
        };
        if let Some((_, name)) = l.split_once(" for ") {
            let name = name.trim_end_matches('.').to_owned();
            if !v.contains(&name) {
                v.push(name);
            }
        }
    }
    v
}

/// 没有嵌在文件里的中日韩字体，换成 Windows 自带的。
mod cjk {
    use std::collections::BTreeSet;

    use crate::substitute::{SCRIPTS, faces, folder};

    /// 打印机里常有的字体，每种文字一行；文件用到它们不会特地说。
    const USUAL: [&[&str]; SCRIPTS.len()] = [
        &[
            "STSong-Light",
            "STSongStd-Light",
            "AdobeSongStd-Light",
            "SimSun",
            "NSimSun",
            "STSong",
            "STFangsong-Light",
            "STKaiti-Regular",
            "KaiTi",
            "FangSong",
            "SimHei",
            "STHeiti-Regular",
            "AdobeHeitiStd-Regular",
            "MicrosoftYaHei",
        ],
        &[
            "MSung-Light",
            "MSungStd-Light",
            "AdobeMingStd-Light",
            "MingLiU",
            "PMingLiU",
            "MHei-Medium",
            "MicrosoftJhengHei",
        ],
        &[
            "Ryumin-Light",
            "HeiseiMin-W3",
            "KozMinPro-Regular",
            "KozMinPr6N-Regular",
            "MS-Mincho",
            "MS-PMincho",
            "GothicBBB-Medium",
            "HeiseiKakuGo-W5",
            "KozGoPro-Medium",
            "KozGoPr6N-Medium",
            "MS-Gothic",
            "MS-PGothic",
        ],
        &[
            "HYSMyeongJo-Medium",
            "HYSMyeongJoStd-Medium",
            "AdobeMyungjoStd-Medium",
            "HYGoThic-Medium",
        ],
    ];

    /// 竖排时字怎么放：往下走一个字，原点在字的上方正中。换上的字体说的不是这个意思。
    /// 只取轮廓时不给横排的宽度，看外框猜是不是半角。
    const UPRIGHT: &str = "/CDevProc { pop pop pop pop pop \
        5 index dup 0 eq { pop 1 index 0.5 gt { 1 } { 0.5 } ifelse } if \
        2 div 0 -1 3 -1 roll 0.88 }";

    /// 文件里提到的名字 `/方正书宋-GBK-EUC-H`：字体名和编码。
    fn named(ps: &[u8]) -> BTreeSet<(usize, &str)> {
        let mut found = BTreeSet::new();
        for (i, _) in ps.iter().enumerate().filter(|(_, c)| **c == b'/') {
            let rest = &ps[i + 1..ps.len().min(i + 96)];
            let plain = |c: &u8| c.is_ascii_alphanumeric() || b"-_+,.*".contains(c);
            let n = rest.iter().position(|c| !plain(c)).unwrap_or(rest.len());
            let Ok(name) = std::str::from_utf8(&rest[..n]) else {
                continue;
            };
            if !(name.ends_with("-H") || name.ends_with("-V")) {
                continue;
            }
            if SCRIPTS
                .iter()
                .any(|s| s.codes.iter().any(|c| name.starts_with(c)))
            {
                // 光是编码的名字，前面没有字体。
                continue;
            }
            for (k, s) in SCRIPTS.iter().enumerate() {
                let cut = s.codes.iter().filter_map(|c| name.find(&format!("-{c}")));
                if let Some(at) = cut.min().filter(|at| *at > 0) {
                    found.insert((k, &name[..at]));
                    break;
                }
            }
        }
        found
    }

    /// 写给 Ghostscript 的对照表。
    pub fn map(ps: &[u8]) -> String {
        let dir = folder();
        let usual = USUAL.iter().enumerate();
        let mut all: BTreeSet<(usize, &str)> = usual
            .flat_map(|(k, names)| names.iter().map(move |n| (k, *n)))
            .collect();
        all.extend(named(ps));
        let mut s = String::new();
        for (k, name) in all {
            let script = &SCRIPTS[k];
            let face = faces(script, name, false)
                .into_iter()
                .find(|f| dir.join(f.0).is_file());
            if let Some((file, k)) = face {
                let path = dir.join(file).to_string_lossy().replace('\\', "/");
                let (order, more) = script.order;
                s.push_str(&format!(
                    "/{name} << /FileType /TrueType /Path ({path}) /SubfontID {k} /CSI [({order}) {more}] {UPRIGHT} >> ;\n"
                ));
            }
        }
        s
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn picks_out_font_names() {
            let ps = b"/F1 /FZSSK--GBK1-0-GBK-EUC-H findfont /A-H /Foo-UniJIS-UTF16-V /90ms-RKSJ-H";
            let got: Vec<_> = super::named(ps).into_iter().collect();
            assert_eq!(got, [(0, "FZSSK--GBK1-0"), (2, "Foo")]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_program() {
        assert_eq!(
            program(b"\x04%!PS-Adobe-3.0\n"),
            Some(&b"%!PS-Adobe-3.0\n"[..])
        );
        let printed = b"\x1b%-12345X@PJL JOB\n@PJL ENTER LANGUAGE=POSTSCRIPT \n%!PS\n1\n\x1b%-12345X@PJL EOJ\n";
        assert_eq!(program(printed), Some(&b"%!PS\n1\n"[..]));
        let mut dos = DOS.to_vec();
        for n in [34u32, 5, 0, 0, 30, 4] {
            dos.extend(n.to_le_bytes());
        }
        dos.extend(b"\xff\xffTIFF%!PS\n%%tail");
        assert_eq!(program(&dos), Some(&b"%!PS\n"[..]));
        assert_eq!(program(b"%!PS-AdobeFont-1.0: X"), None);
        assert_eq!(program(b"%PDF-1.4"), None);
        assert_eq!(program(DOS), None);
    }
    const EPS: &str =
        "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 200 100\n%%EndComments\n1 0 0 setrgbcolor ";

    fn show(name: &str, ps: &str) -> Result<Arc<dyn Session>, String> {
        let source = Arc::new(Source::from_vec(name, ps.as_bytes().to_vec()));
        open(&source).unwrap().map_err(|e| crate::explain(&e))
    }

    /// 纸有多大、中间那一点什么颜色、有没有话说。
    fn look(name: &str, ps: &str) -> ((f32, f32), [u8; 3], Option<String>) {
        let s = show(name, ps).unwrap();
        let r = s
            .decode(&DecodeRequest::full(1), &CancelToken::default())
            .unwrap();
        let p = crate::pixels::to_rgba(r, s.info().orientation).unwrap();
        let at = (p.h as usize / 2 * p.w as usize + p.w as usize / 2) * 4;
        let size = s.page_points().unwrap();
        (size, p.data[at..][..3].try_into().unwrap(), note(&*s))
    }

    /// 旁边没放 Ghostscript 时只能跳过；`app/ghostscript.ps1` 会放好它。
    #[test]
    fn draws_and_says_what_is_wrong() {
        if find().is_none() {
            eprintln!("没有 {EXE}，跳过");
            return assert!(show("a.eps", EPS).err().unwrap().contains(EXE));
        }
        let red = |p: [u8; 3]| p[0] > 200 && p[1] < 60;
        let (size, dot, said) = look(
            "a.eps",
            &format!("{EPS} 10 10 180 80 rectfill showpage 42 = quit"),
        );
        assert!(
            size == (200.0, 100.0) && red(dot) && said.is_none(),
            "{size:?} {dot:?}"
        );
        // 大小写在最后、画完没说出这一页的。
        let late = EPS.replace("0 0 200 100", "(atend)");
        let tail = "%%Trailer\n%%BoundingBox: 50 20 150 80\n%%EOF\n";
        let (size, dot, _) = look("b.eps", &format!("{late} 10 10 180 80 rectfill\n{tail}"));
        assert!(size == (100.0, 60.0) && red(dot), "{size:?} {dot:?}");
        // 老版本 AI：没写自己是 EPS。
        let (size, dot, _) = look(
            "c.ai",
            &format!("{} 10 10 180 80 rectfill", EPS.replace(" EPSF-3.0", "")),
        );
        assert!(size == (200.0, 100.0) && red(dot), "{size:?} {dot:?}");
        // 横放的纸转正，字体缺了要说。
        let (size, _, said) = look(
            "d.ps",
            "%!PS-Adobe-3.0\n%%Orientation: Landscape\n%%DocumentPaperSizes: letter\n%%EndComments\n\
             612 0 translate 90 rotate /NoSuchFont findfont 40 scalefont setfont\n\
             60 300 moveto (some words) show showpage",
        );
        assert_eq!(size, (792.0, 612.0));
        assert!(said.unwrap().contains("NoSuchFont"));
        // 竖排：写的字和取的轮廓在同一处，长音符号竖着。
        for how in ["show", "false charpath fill"] {
            let (_, dot, _) = look(
                "v.eps",
                &format!(
                    "{EPS} /Ryumin-Light-90ms-RKSJ-V findfont 90 scalefont setfont \
                     1 0 0 setrgbcolor 101 95 moveto <815b> {how} showpage"
                ),
            );
            assert!(dot[1] < 200, "{how} {dot:?}");
        }
        // 前面的页画好了，后面出错：看得到，但要说。
        let (_, _, said) = look("e.ps", "%!PS\n9 9 99 99 rectfill showpage wat showpage");
        assert!(said.unwrap().contains("wat"));
        // 一页都没画完的不算打开了。
        for (ps, why) in [
            (format!("{EPS} 10 10 180 80 rectfill wat showpage"), "wat"),
            ("%!PS\n% 空的".into(), "什么也没画"),
            (
                "%!PS\n(C:/Windows/win.ini) (r) file showpage".into(),
                "没有准许",
            ),
            (
                "%!PS\n(ariadne-should-not-exist) (w) file showpage".into(),
                "没有准许",
            ),
            ("%!PS\n(%pipe%whoami) (r) file showpage".into(), "没有准许"),
        ] {
            let e = show("f.ps", &ps).err().unwrap();
            assert!(e.starts_with("打不开") && e.contains(why), "{e}");
        }
    }
}
