//! 同一文件夹里能看能放的文件，按资源管理器那样的自然顺序排。

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// 换文件时会停下来的类型。别的类型仍可直接打开，只是翻文件时跳过（比如字幕）。
const MEDIA: &str = " jpg jpeg jpe jfif png apng gif webp avif jxl jp2 j2k heic heif tif tiff bmp ico tga \
qoi pnm ppm pgm pbm pcx dds svg svgz exr hdr psd psb psp pspimage xcf kra ora dng cr2 cr3 nef nrw arw raf orf rw2 pef srw \
emf wmf emz wmz ani cur jxr wdp hdp \
mp4 m4v mov mkv webm avi wmv asf flv rm rmvb ts mts m2ts mpg mpeg vob ogv 3gp 3g2 mxf \
mp3 flac wav m4a aac ogg oga opus wma ra ape wv tta aif aiff amr ac3 dts mka thd mlp dsf dff mod s3m xm it \
mid midi kar rmi pdf epub mobi azw azw3 fb2 chm djvu djv xps oxps ps eps ai rtf \
docx docm dotx doc dot xlsx xlsm xltx xltm xlam xlsb xls xlt pptx pptm ppsx potx ppt pps pot \
odt ott fodt ods ots fods odp otp fodp odg odf \
stl obj ply gltf glb 3mf off dae fbx step stp iges igs brep las laz pcd xyz e57 pdb cif mol sdf splat spz \
dxf dwg gds gbr gerber kicad_pcb kicad_sch drawio excalidraw vsd vsdx geojson topojson kml kmz gpx shp \
gpkg mbtiles pmtiles osm pbf fgb mvt gml igc nmea \
ttf otf ttc otc woff woff2 dcm nii nrrd mha mhd mgz fits fit fts mrc lif nd2 czi lsm ";

/// 文字类的文件自成一组：看小说、看代码时翻到下一个文字文件，看片时不会停在说明文件上。
const TEXT: &str = " txt text md markdown log nfo diz csv tsv json jsonl xml yaml yml toml ini html htm xhtml mhtml ipynb tex bib \
sqlite sqlite3 db3 dbf parquet feather arrow ";

/// 音乐页的曲目列表里列出的类型。
const SOUND: &str = " mp3 flac wav m4a aac ogg oga opus wma ra ape wv tta aif aiff amr ac3 dts mka thd mlp dsf dff \
mod s3m xm it mid midi kar rmi ";

/// 照片和图画：胶片条里列出来，放映时一张张换。
const PICTURE: &str = " jpg jpeg jpe jfif png apng gif webp avif jxl jp2 j2k heic heif tif tiff bmp ico tga \
qoi pnm ppm pgm pbm pcx dds svg svgz exr hdr psd psb psp pspimage xcf kra ora dng cr2 cr3 nef nrw arw raf orf rw2 pef srw \
emf wmf emz wmz ani cur jxr wdp hdp ";

fn listed(p: &Path, list: &str) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| list.contains(&format!(" {} ", e.to_ascii_lowercase())))
}

pub fn is_media(p: &Path) -> bool {
    listed(p, MEDIA)
}

fn is_text(p: &Path) -> bool {
    listed(p, TEXT) || !is_media(p) && ariadne_read::is_code(p)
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
        assert!(is_media(Path::new("x/A.MID")));
        assert!(!is_media(Path::new("x/a.srt")));
        assert!(!is_media(Path::new("x/noext")));
        // 能进曲目列表的，换文件时也都要停下来。
        assert!(
            SOUND
                .split_whitespace()
                .all(|e| MEDIA.contains(&format!(" {e} ")))
        );
        assert!(!is_sound(Path::new("x/cover.jpg")));
        // 每种类型只属于一组，.ts 是视频不是代码。
        assert!(
            TEXT.split_whitespace()
                .all(|e| !MEDIA.contains(&format!(" {e} ")))
        );
        assert!(is_text(Path::new("x/main.rs")) && is_text(Path::new("x/a.TXT")));
        assert!(!is_text(Path::new("x/a.ts")) && !is_text(Path::new("x/a.srt")));
    }
}
