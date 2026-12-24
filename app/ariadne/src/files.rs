//! 同一文件夹里能看能放的文件，按资源管理器那样的自然顺序排。

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// 换文件时会停下来的类型，连同 [`SOUND`]、[`PICTURE`] 和解码器自己认的。别的类型仍可直接
/// 打开，只是翻文件时跳过（比如字幕）。
const MEDIA: &str = " mp4 m4v f4v mov mkv mk3d webm avi divx wmv asf flv rm rmvb ts mts m2ts m2t trp tp \
mpg mpeg mpe m1v m2v vob ogv ogm 3gp 3g2 mxf dv wtv nut y4m ivf amv h264 264 h265 hevc 265 \
pdf epub mobi azw azw3 fb2 chm djvu djv xps oxps ps eps ai rtf \
docx docm dotx doc dot xlsx xlsm xltx xltm xlam xlsb xls xlt pptx pptm ppsx thmx potx ppt pps pot \
odt ott oth fodt ods ots fods odp otp fodp odg otg fodg odf \
stl obj ply gltf glb 3mf off dae fbx usdz step stp iges igs brep las laz pcd xyz e57 pdb cif mol sdf splat spz \
dxf dwg gds gbr gerber kicad_pcb kicad_sch drawio excalidraw vsd vsdx geojson topojson kml kmz gpx shp \
gpkg mbtiles pmtiles osm pbf fgb mvt gml igc nmea \
ttf otf ttc otc woff woff2 eot dfont pfb pfa dcm nii nrrd mha mhd mgz fits fit fts xisf mrc lif nd2 lsm ";

/// 文字类的文件自成一组：看小说、看代码时翻到下一个文字文件，看片时不会停在说明文件上。
const TEXT: &str = " txt text md markdown log nfo diz csv tsv json jsonl xml yaml yml toml ini html htm xhtml mhtml ipynb tex bib \
sqlite sqlite3 db3 dbf parquet feather arrow ";

/// 音乐页的曲目列表里列出的类型。
const SOUND: &str = " mp3 flac wav m4a m4b m4r aac ogg oga opus spx wma ra ape wv tta tak mpc shn caf \
aif aiff aifc au snd voc w64 rf64 amr awb ac3 eac3 ec3 dts dtshd mka mp2 thd mlp dsf dff \
mod s3m xm it 669 far med mtm okt stm ult mid midi kar rmi ";

/// 照片和图画：胶片条里列出来，放映时一张张换。
const PICTURE: &str = " jpg jpeg jpe jfif png apng jng mng gif webp avif jxl jp2 j2k jpx jph jls heic heif \
hif tif tiff bmp ico icns tga qoi pnm ppm pgm pbm pam pfm pcx dcx dds ktx ktx2 svg svgz exr hdr psd psb psp pspimage \
xcf kra ora pdn procreate ase aseprite afphoto afdesign x3f dng cr2 cr3 crw nef nrw arw sr2 srf raf orf rw2 pef srw \
3fr fff iiq dcr kdc mef mos mrw erf rwl emf wmf emz wmz cdr cgm wpg ani cur jxr wdp hdp sgi rgb ras sun xbm xpm xwd \
pct pict pic dpx cin mpo flif bpg wbmp iff lbm ";

fn listed(p: &Path, list: &str) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| list.contains(&format!(" {} ", e.to_ascii_lowercase())))
}

fn is_listed(p: &Path) -> bool {
    listed(p, MEDIA) || listed(p, SOUND) || listed(p, PICTURE)
}

pub fn is_media(p: &Path) -> bool {
    is_listed(p) || !is_text(p) && !is_companion(p) && ariadne_read::knows(p)
}

fn is_text(p: &Path) -> bool {
    listed(p, TEXT) || !is_listed(p) && ariadne_read::is_code(p)
}

/// 不单独停的：字幕、播放列表，和打开主文件时一起读了的。
fn is_companion(p: &Path) -> bool {
    let with = " webvtt scc sts srv smi m3u m3u8 pls xspf \
shx prj cpg sbn sbx ids tfw mtl raw img bil bip bsq dat lbl mih vrt gdbtablx wal crc scr ";
    listed(p, with)
        || p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| crate::subs::TYPES.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn is_picture(p: &Path) -> bool {
    listed(p, PICTURE)
}

pub fn is_sound(p: &Path) -> bool {
    listed(p, SOUND)
}

pub fn is_midi(p: &Path) -> bool {
    listed(p, " mid midi kar rmi ")
}

pub fn is_lyrics(p: &Path) -> bool {
    listed(p, " lrc ")
}

/// `path` 所在文件夹的文件和它自己的位置；`path` 自己总在里面。
pub fn siblings(path: &Path) -> (Vec<PathBuf>, usize) {
    let same = if is_text(path) { is_text } else { is_media };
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
    v.sort_by(|a, b| natural(&name(a), &name(b)));
    let at = v.iter().position(|p| p == path).unwrap_or(0);
    (v, at)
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
            TEXT.split_whitespace()
                .all(|e| !is_listed(&Path::new("x").with_extension(e)))
        );
        assert!(is_text(Path::new("x/main.rs")) && is_text(Path::new("x/a.TXT")));
        assert!(!is_text(Path::new("x/a.ts")) && !is_text(Path::new("x/a.srt")));
    }
}
