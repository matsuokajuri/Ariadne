//! 同一文件夹里能看能放的文件，按资源管理器那样的自然顺序排。

use std::cmp::{Ordering, Reverse};
use std::path::{Path, PathBuf};

use ariadne_lang::Key;

use crate::settings;

/// 一小组扩展名：在设置里叫什么，资源管理器的“类型”里叫什么（“MP4 视频”），有哪些。
pub struct Part {
    pub name: Key,
    pub kind: Key,
    /// 两头和中间都有空格，常见的在前。
    pub list: &'static str,
}

const fn part(name: Key, kind: Key, list: &'static str) -> Part {
    Part { name, kind, list }
}

// 换文件时会停下来的类型：下面几类，和解码器自己认的。别的类型仍可直接打开，只是翻文件时跳过
// （比如字幕）。登记“打开方式”时也照这几类（`opens.rs`）。

/// 视频。
pub const VIDEO: &[Part] = &[
    part(
        key!("常用格式"),
        key!("视频"),
        " mp4 mkv mov avi webm wmv flv m4v ts m2ts mts mpg mpeg vob rmvb rm 3gp ",
    ),
    part(
        key!("其他格式"),
        key!("视频"),
        " f4v mk3d divx asf trp tp m2t mpe m1v m2v ogv ogm 3g2 mxf dv wtv nut y4m ivf amv \
h264 264 h265 hevc 265 ",
    ),
];

/// 音乐页的曲目列表里列出的类型。
pub const SOUND: &[Part] = &[
    part(
        key!("常用格式"),
        key!("音频"),
        " mp3 flac m4a wav aac ogg opus wma ape m4b aif aiff ",
    ),
    part(Key("MIDI"), key!("MIDI 音乐"), " mid midi kar rmi "),
    part(
        key!("其他无损和录音格式"),
        key!("音频"),
        " wv tta tak mpc dsf dff shn caf w64 rf64 aifc au snd voc oga spx ra m4r amr awb ",
    ),
    part(
        key!("影碟格式"),
        key!("音频"),
        " ac3 eac3 ec3 dts dtshd mka mp2 thd mlp ",
    ),
    part(
        key!("模块音乐"),
        key!("模块音乐"),
        " mod s3m xm it 669 far med mtm okt stm ult ",
    ),
];

/// 照片和图画：胶片条里列出来，放映时一张张换。
pub const PICTURE: &[Part] = &[
    part(
        key!("常用格式"),
        key!("图片"),
        " jpg jpeg png webp heic heif avif gif bmp tif tiff svg ico jxl ",
    ),
    part(
        key!("相机 RAW"),
        key!("相机 RAW"),
        " dng cr2 cr3 crw nef nrw arw sr2 srf raf orf rw2 pef srw 3fr fff iiq dcr kdc mef mos mrw \
erf rwl x3f ",
    ),
    part(
        key!("绘图和设计软件"),
        key!("设计文件"),
        " psd psb psp pspimage xcf kra ora pdn procreate ase aseprite afphoto afdesign ",
    ),
    part(
        key!("矢量图"),
        key!("矢量图"),
        " svgz emf wmf emz wmz cdr cgm wpg pct pict pic ",
    ),
    part(
        key!("其他格式"),
        key!("图片"),
        " jpe jfif apng jng mng jp2 j2k jpx jph jls hif icns tga qoi pnm ppm pgm pbm pam pfm pcx dcx \
dds ktx ktx2 exr hdr ani cur jxr wdp hdp sgi rgb ras sun xbm xpm xwd dpx cin mpo flif bpg wbmp \
iff lbm ",
    ),
];

/// 文档和书。
pub const PAPER: &[Part] = &[
    part(
        key!("固定版式文档"),
        key!("文档"),
        " pdf xps oxps djvu djv ps eps ai ",
    ),
    part(
        key!("电子书"),
        key!("电子书"),
        " epub mobi azw azw3 fb2 chm ",
    ),
    part(
        key!("文字文档"),
        key!("文档"),
        " docx doc docm dotx dot rtf odt ott oth fodt ",
    ),
    part(
        key!("表格"),
        key!("表格"),
        " xlsx xls xlsm xlsb xltx xltm xlam xlt ods ots fods ",
    ),
    part(
        key!("幻灯片"),
        key!("幻灯片"),
        " pptx ppt pptm ppsx pps potx pot thmx odp otp fodp ",
    ),
    part(key!("绘图和公式"), key!("文档"), " odg otg fodg odf "),
];

/// 三维、图纸、地图、字体，和医学、天文、显微镜的数据。
pub const SPECIAL: &[Part] = &[
    part(
        key!("三维模型"),
        key!("三维模型"),
        " stl obj ply gltf glb 3mf off dae fbx usdz step stp iges igs brep splat spz ",
    ),
    part(key!("点云"), key!("点云"), " las laz pcd xyz e57 "),
    part(key!("分子和晶体"), key!("分子结构"), " pdb cif mol sdf "),
    part(
        key!("图纸和图表"),
        key!("图纸"),
        " dwg dxf gds gbr gerber kicad_pcb kicad_sch vsd vsdx drawio excalidraw ",
    ),
    part(
        key!("地图和轨迹"),
        key!("地图"),
        " kml kmz gpx shp geojson topojson gpkg mbtiles pmtiles osm pbf fgb mvt gml igc nmea ",
    ),
    part(
        key!("文件类型", "字体"),
        key!("文件类型", "字体"),
        " ttf otf ttc otc woff woff2 eot dfont pfb pfa ",
    ),
    part(
        key!("医学、天文和显微镜"),
        key!("科学数据"),
        " dcm nii nrrd mha mhd mgz fits fit fts xisf mrc lif nd2 lsm ",
    ),
];

/// 文字类的文件自成一组：看小说、看代码时翻到下一个文字文件，看片时不会停在说明文件上。
pub const TEXT: &[Part] = &[
    part(
        key!("文本"),
        key!("文本"),
        " txt text md markdown log nfo diz tex bib ini ",
    ),
    part(
        key!("数据"),
        key!("数据"),
        " csv tsv json jsonl xml yaml yml toml ipynb ",
    ),
    part(key!("网页"), key!("网页"), " html htm xhtml mhtml "),
    part(
        key!("数据库和数据表"),
        key!("数据"),
        " sqlite sqlite3 db3 dbf parquet feather arrow ",
    ),
];

/// 播放列表。
pub const LISTS: &[Part] = &[part(
    key!("播放列表"),
    key!("播放列表"),
    " m3u m3u8 pls xspf ",
)];

fn listed(p: &Path, list: &str) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| list.contains(&format!(" {} ", e.to_ascii_lowercase())))
}

fn among(p: &Path, parts: &[Part]) -> bool {
    parts.iter().any(|g| listed(p, g.list))
}

fn is_listed(p: &Path) -> bool {
    [PAPER, SPECIAL, VIDEO, SOUND, PICTURE]
        .iter()
        .any(|l| among(p, l))
}

pub fn is_media(p: &Path) -> bool {
    is_listed(p) || !is_text(p) && !is_companion(p) && ariadne_read::knows(p)
}

pub fn is_text(p: &Path) -> bool {
    among(p, TEXT) || !is_listed(p) && ariadne_read::is_code(p)
}

/// 不单独停的：字幕、播放列表，和打开主文件时一起读了的。
fn is_companion(p: &Path) -> bool {
    let with = " webvtt scc sts srv smi \
shx prj cpg sbn sbx ids tfw mtl raw img bil bip bsq dat lbl mih vrt gdbtablx wal crc scr ";
    listed(p, with)
        || among(p, LISTS)
        || p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| crate::subs::TYPES.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn is_picture(p: &Path) -> bool {
    among(p, PICTURE)
}

pub fn is_sound(p: &Path) -> bool {
    among(p, SOUND)
}

pub fn is_midi(p: &Path) -> bool {
    listed(p, " mid midi kar rmi ")
}

pub fn is_lyrics(p: &Path) -> bool {
    listed(p, " lrc ")
}

/// 要不要当视频接着放：不是图，不是歌，也不是文档。
pub fn is_video(p: &Path) -> bool {
    among(p, VIDEO)
}

/// 设置里说只走同一类时，哪些算一类。
fn kind(p: &Path) -> u8 {
    match p {
        p if is_text(p) => 0,
        p if is_picture(p) => 1,
        p if is_sound(p) => 2,
        p if is_video(p) => 3,
        _ => 4,
    }
}

/// `path` 所在文件夹的文件和它自己的位置；`path` 自己总在里面。怎么排、走哪些听设置的。
pub fn siblings(path: &Path) -> (Vec<PathBuf>, usize) {
    let set = settings::now();
    // 打开的是文件夹时，`path` 是编出来的，没有哪一类。
    let near = set.around == 1 && path.is_file();
    let own = kind(path);
    let same = |p: &Path| {
        if own == 0 {
            is_text(p)
        } else {
            is_media(p) && (!near || kind(p) == own)
        }
    };
    let mut v: Vec<PathBuf> = path
        .parent()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p == path || same(p) && p.is_file())
        .collect();
    if !v.iter().any(|p| p == path) {
        v.push(path.to_path_buf());
    }
    sort(&mut v, set.sort);
    let at = v.iter().position(|p| p == path).unwrap_or(0);
    (v, at)
}

/// 文件夹里能打开的文件，照设置里说的排。
pub fn inside(dir: &Path) -> Vec<PathBuf> {
    // 编一个里面的路径，列出来再去掉它。
    let (mut v, _) = siblings(&dir.join("\u{0}"));
    v.retain(|p| p.is_file());
    v
}

/// 照设置里说的排。
pub fn arrange(v: &mut [PathBuf]) {
    sort(v, settings::now().sort);
}

/// 0 名字，1 新的在前，2 大的在前，3 类型；一样的再按名字。
fn sort(v: &mut [PathBuf], by: u8) {
    let named = |a: &PathBuf, b: &PathBuf| natural(&name(a), &name(b));
    v.sort_by(named);
    let about = |p: &PathBuf| std::fs::metadata(p).ok();
    match by {
        1 => v.sort_by_cached_key(|p| Reverse(about(p).and_then(|m| m.modified().ok()))),
        2 => v.sort_by_cached_key(|p| Reverse(about(p).map(|m| m.len()))),
        3 => v.sort_by_cached_key(|p| {
            p.extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        }),
        _ => {}
    }
}

pub fn name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 数字按大小比：第 2 集排在第 10 集前面。
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s.trim_start_matches('0').to_owned()
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let o = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = ["第10集.mkv", "第2集.mkv", "a01.png", "A1b.png", "第1集.mkv"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(
            v,
            ["a01.png", "A1b.png", "第1集.mkv", "第2集.mkv", "第10集.mkv"]
        );
    }

    #[test]
    fn other_orders() {
        let dir = std::env::temp_dir().join(format!("ariadne-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, size, age) in [("b.png", 3, 30), ("a.txt", 1, 10), ("c.jpg", 2, 20)] {
            let f = std::fs::File::create(dir.join(n)).unwrap();
            f.set_len(size).unwrap();
            let now = std::time::SystemTime::now();
            f.set_modified(now - std::time::Duration::from_secs(age))
                .unwrap();
        }
        let by = |how| {
            let mut v: Vec<PathBuf> = ["a.txt", "b.png", "c.jpg"]
                .iter()
                .map(|n| dir.join(n))
                .collect();
            sort(&mut v, how);
            v.iter().map(|p| name(p)).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(by(0), "a.txt b.png c.jpg");
        assert_eq!(by(1), "a.txt c.jpg b.png");
        assert_eq!(by(2), "b.png c.jpg a.txt");
        assert_eq!(by(3), "c.jpg b.png a.txt");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn media_types() {
        assert!(is_media(Path::new("x/A.MID")) && is_media(Path::new("x/a.fits")));
        assert!(!is_media(Path::new("x/a.srt")));
        assert!(!is_media(Path::new("x/noext")));
        // 没一个个列出来的，解码器认就算；代码还是代码。
        assert!(is_media(Path::new("x/a.blend")));
        assert!(!is_media(Path::new("x/a.rs")) && is_text(Path::new("x/a.rs")));
        assert!(!is_media(Path::new("x/a.braw")));
        assert!(!is_sound(Path::new("x/cover.jpg")));
        // 每种类型只属于一组，.ts 是视频不是代码。
        assert!(
            TEXT.iter()
                .flat_map(|g| g.list.split_whitespace())
                .all(|e| !is_listed(&Path::new("x").with_extension(e)))
        );
        assert!(is_text(Path::new("x/main.rs")) && is_text(Path::new("x/a.TXT")));
        assert!(!is_text(Path::new("x/a.ts")) && !is_text(Path::new("x/a.srt")));
    }
}
