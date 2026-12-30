//! 同一文件夹里能看能放的文件，按资源管理器那样的自然顺序排。

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use ariadne_lang::Key;

use crate::disc;
use crate::settings;
use crate::shell::{self, Place};

/// 一小组扩展名：在设置里叫什么，资源管理器的“类型”里叫什么（“MP4 视频”），有哪些。
pub struct Part {
    pub name: Key,
    pub kind: Key,
    /// 用空格隔开，常见的在前。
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
h264 264 h265 hevc 265 vvc evc avs2 avs3 ",
    ),
    part(
        key!("游戏、监控和专业设备"),
        key!("视频"),
        " mjpg mjpeg mj2 obu apv ismv nsv viv gxf cine ser dav kux ifv ivr ty mvi flm cdxl bik smk roq thp usm vqa moflex mods xmv cpk film hnm yop wve 4xm fli flc anm ",
    ),
    part(key!("影碟"), key!("影碟"), " ifo mpls "),
    part(key!("终端录像"), key!("终端录像"), " cast ttyrec "),
];

/// 音乐页的曲目列表里列出的类型。
pub const SOUND: &[Part] = &[
    part(
        key!("常用格式"),
        key!("音频"),
        " mp3 flac m4a wav aac ogg opus wma ape m4b aif aiff ",
    ),
    part(
        Key("MIDI"),
        key!("MIDI 音乐"),
        " mid midi kar rmi xmi hmi hmp mus ",
    ),
    part(
        key!("其他无损和录音格式"),
        key!("音频"),
        " wv tta tak mpc dsf dff shn caf w64 rf64 aifc au snd voc oga spx ra m4r amr awb 3ga ",
    ),
    part(
        key!("影碟格式"),
        key!("音频"),
        " ac3 eac3 ec3 dts dtshd mka mp2 thd mlp ",
    ),
    part(
        key!("游戏、电话和录音设备"),
        key!("音频"),
        " adx hca brstm bfstm bcstm ast vag xvag msf fsb at3 aa3 oma omg aea ac4 iamf m2a mpa qoa gsm g722 g729 sbc aptx aptxhd qcp dss nist sph sox lc3 osq rka bonk vqf laf wsd dfpwm ",
    ),
    part(
        key!("模块音乐"),
        key!("模块音乐"),
        " mod s3m xm it 669 far med mtm okt stm ult ",
    ),
    part(
        key!("歌声合成工程和铃声"),
        key!("歌曲"),
        " vsqx vsq vpr ust ustx svp s5p ccs ccst rtttl rtx imy ",
    ),
    // `.abc` 和 `.gpx` 多半是别的东西，看内容才知道，不列在这里。
    part(
        key!("乐谱"),
        key!("乐谱"),
        " musicxml mxl mscz mscx gp gp3 gp4 gp5 gtp ",
    ),
    part(
        key!("音乐制作工程"),
        key!("歌曲"),
        " als rpp flp mmp mmpz aup3 aup ",
    ),
];

/// 照片和图画：胶片条里列出来，放映时一张张换。
pub const PICTURE: &[Part] = &[
    part(
        key!("常用格式"),
        key!("图片"),
        " jpg jpeg png webp heic heif livp avif gif bmp tif tiff svg ico jxl ",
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
        " psd psb psp pspimage xcf kra ora pdn mdp procreate ase aseprite afphoto afdesign afpub af xd ",
    ),
    part(
        key!("矢量图"),
        key!("矢量图"),
        " svgz emf wmf emz wmz cdr cdt cmx cgm wpg pct pict pic ",
    ),
    part(
        key!("其他格式"),
        key!("图片"),
        " jpe jfif apng jng mng jp2 j2k jpx jph jls hif icns tga qoi pnm ppm pgm pbm pam pfm pcx dcx \
dds ktx ktx2 exr hdr ani cur icl jxr wdp hdp sgi rgb ras sun xbm xpm xwd dpx cin mpo flif bpg wbmp \
iff lbm ",
    ),
];

/// 文档和书。
pub const PAPER: &[Part] = &[
    part(
        key!("固定版式文档"),
        key!("文档"),
        " pdf xps oxps ofd caj djvu djv ps eps ai ",
    ),
    part(
        key!("电子书"),
        key!("电子书"),
        " epub mobi azw azw3 azw4 prc kfx fb2 fb3 umd snb lrf tcr chm hlp ",
    ),
    part(
        key!("文字文档"),
        key!("文档"),
        " docx doc docm dotx dotm dot wps wpt rtf odt ott oth odm fodt sxw stw sxg hwp hwpx hwt hwtx pages wpd wp wp4 \
wp5 wp6 wri abw zabw uof uot ",
    ),
    part(
        key!("表格"),
        key!("表格"),
        " xlsx xls xlsm xlsb xltx xltm xlam xlt xla et ett ods ots fods sxc stc slk dif numbers gnumeric \
wks wk1 wk3 wk4 123 wq1 wq2 wb1 wb2 wb3 qpw xlr wdb uos ",
    ),
    part(
        key!("幻灯片"),
        key!("幻灯片"),
        " pptx ppt pptm ppsx ppsm pps potx potm pot thmx dps dpt odp otp fodp sxi sti key uop ",
    ),
    part(
        key!("笔记、出版物和项目"),
        key!("文档"),
        " one onetoc2 enex goodnotes sdocx rmdoc note apkg colpkg xopp xoj fdx fountain spmd fadein highland celtx scrivx pub indd indt idml idms icml sla mpp mpt mpx xer gan planner twb twbx ",
    ),
    part(
        key!("绘图和公式"),
        key!("文档"),
        " odg otg fodg odf sxd std sxm ggb ",
    ),
    part(
        key!("邮件、日历和名片"),
        key!("文档"),
        " eml msg emlx mbox mbx oft nws tnef p7m pst ost dbx olm ics ical ifb vcs vcf vcard ",
    ),
    part(
        key!("思维导图"),
        key!("思维导图"),
        " xmind mindnode mmap mmat mm km opml smmx itmz emmx ",
    ),
    part(
        key!("棋谱"),
        key!("棋谱"),
        " pgn sgf kif kifu csa xqf ki2 ki2u gib ngf ugi fen epd ",
    ),
];

/// 三维、动画、图纸、地图、字体，和医学、天文、显微镜的数据。
pub const SPECIAL: &[Part] = &[
    part(
        key!("三维模型"),
        key!("三维模型"),
        " stl obj ply gltf glb 3mf off dae zae fbx abc bvh usd usda usdc usdz step stp iges igs brep brp fcstd sat sab smt smb splat spz \
3ds 3dm ifc ifczip wrl wrz vrml x3d x3dz x3dv x3dvz iv amf drc lwo ac3d acc blend ma vox gox qb binvox vrm pmx pmd md2 md3 mdl smd md5mesh md5anim iqm psk pskx psa b3d mdx ms3d \
ogex nff irrmesh q3o q3s cob ter csm lws \
sldprt sldasm ipt iam psm f3d catpart catproduct max rvt rfa schem schematic litematic mcstructure nbt bbmodel \
msh inp nas unv su2 cdb k citygml cityjson ",
    ),
    part(key!("Flash 动画"), key!("Flash 动画"), " swf fla xfl "),
    part(key!("点云"), key!("点云"), " las laz pcd xyz e57 "),
    part(
        key!("分子和晶体"),
        key!("分子结构"),
        " pdb pdbqt pqr cif bcif mmtf mol mol2 sdf gro cml vasp gjf res cdxml cdx ",
    ),
    part(
        key!("图纸和图表"),
        key!("图纸"),
        " dwg dxf dwt dws dgn dwf dwfx w2d slddrw idw catdrawing gds gbr gerber kicad_pcb brd kicad_sch sch kicad_sym kicad_mod lbr pcbdoc schdoc pcblib schlib epro epro2 elibz elibz2 asc asy vsd vsdx vdx drawio excalidraw tldr dia bpmn dmn graphml gexf nwk newick treefile contree nex nexus nxs \
mmd mermaid eddx plt hpgl ",
    ),
    part(
        key!("地图和轨迹"),
        key!("地图"),
        " kml kmz gpx shp geojson topojson gpkg mbtiles pmtiles osm pbf fgb mvt gml igc nmea grd wkt wkb e00 czml qgs qgz ",
    ),
    part(
        key!("文件类型", "字体"),
        key!("文件类型", "字体"),
        " ttf otf ttc otc woff woff2 eot dfont pfb pfa sfd glyphs glif ufoz ttx ",
    ),
    part(
        key!("医学、天文和显微镜"),
        key!("科学数据"),
        " dcm nii nrrd mha mhd mgz fits fit fts xisf mrc lif nd2 lsm czi oif oib zvi h5 hdf5 edf bdf hea vhdr mseed miniseed ms3 seed sac ab1 scf jdx dx jcamp spc spa spg xrdml brml xy xye chi mzml mzxml s1p s2p s3p s4p mf4 abf wdf sp ",
    ),
    part(
        key!("打印和加工路径"),
        key!("打印和加工路径"),
        " gcode gco bgcode ngc tap cnc lbrn lbrn2 sl1 sl1s ctb cbddlp photon goo prz cws pws pw0 pwx dl2p pwmo pwma pwms pwmx pmx2 pwmb pmsq pm3 pm3m pm3r pm3n pm4n pm5 pm5s m5sp px6s ",
    ),
    part(
        key!("绣花图案"),
        key!("绣花图案"),
        " dst dsb dsz pes pec jef sew vp3 hus shv xxx exp pcs pcq u01 emd 10o stx phb phc csd ",
    ),
    part(key!("矢量动画"), key!("矢量动画"), " lottie tgs svga pag "),
    part(
        key!("查找表和色彩配置"),
        key!("色彩配置文件"),
        " cube 3dl spi1d spi3d vlt cdl ccc clf icc icm ",
    ),
    part(
        key!("笔刷、渐变和色板"),
        key!("预设"),
        " abr csh acb aco gpl pal brush brushset swatches kpp ",
    ),
    part(
        key!("剪辑工程"),
        key!("剪辑工程"),
        " prproj aep aepx otio edl fcpxml mlt kdenlive xges osp tscproj wlmp ",
    ),
    part(key!("游戏地图"), key!("游戏地图"), " ldtk tmj "),
];

/// 文字类的文件自成一组：看小说、看代码时翻到下一个文字文件，看片时不会停在说明文件上。
pub const TEXT: &[Part] = &[
    part(
        key!("文本"),
        key!("文本"),
        " txt text md markdown mdown mkd rmd qmd jmd textpack rst adoc asciidoc org textile wiki mediawiki pod man mdoc roff 1 2 3 4 5 6 7 8 9 log nfo diz ans ice cia xb adf idf tnd tex ltx latex lyx ini ",
    ),
    part(
        key!("数据"),
        key!("数据"),
        " csv tsv json jsonl bson cbor msgpack xml yaml yml toml plist ipynb mlx nb cdf ",
    ),
    part(
        key!("网页"),
        key!("网页"),
        " html htm xhtml mhtml mht webarchive maff warc arc wacz ",
    ),
    part(
        key!("数据库和数据表"),
        key!("数据"),
        " mdb accdb odb sqlite sqlite3 db3 dbf parquet feather arrow avro orc ",
    ),
    part(
        key!("统计软件的数据"),
        key!("数据"),
        " sav zsav por dta sas7bdat xpt pzfx prism opj rds rda rdata ",
    ),
    part(
        key!("翻译文件和文献题录"),
        key!("数据"),
        " po mo gmo xlf xliff sdlxliff mqxliff mxliff tmx resx resw strings ris bib enw nbib ciw ",
    ),
    part(
        key!("日志、证书和其他数据"),
        key!("数据"),
        " evtx evt pcap pcapng cap cer crt der pem p7b p7c csr p10 crl safetensors gguf onnx pt pth ckpt pkl pickle joblib ged gedcom eaf textgrid fa fasta fna faa fq fastq gff gff3 gtf bed bedgraph narrowpeak broadpeak sam bam ",
    ),
];

/// 播放列表。
pub const LISTS: &[Part] = &[part(
    key!("播放列表"),
    key!("播放列表"),
    " m3u m3u8 pls xspf wpl zpl asx wax wvx wmx ram dpl mpcpl aimppl4 kpl b4s cue ",
)];

/// 不单独停的：字幕、播放列表，和打开主文件时一起读了的。
const WITH: &str = "bup bdmv udf webvtt sts srv mpl2 mks \
shx prj cpg sbn sbx ids tfw mtl raw img bil bip bsq dat lbl mih vrt gdbtablx wal crc scr";

/// 光盘映像：里面有影片的才列出来，也不登记成默认打开的，双击时系统会把它当光盘装上。
const IMAGE: &str = "iso";

/// 一个扩展名在上面哪几类里，一类一位。
const FILM: u8 = 1;
const TUNE: u8 = 2;
const PHOTO: u8 = 4;
const OTHER: u8 = 8;
const WRITING: u8 = 16;
const COMPANION: u8 = 32;
/// 能看能放的；文字另算。
const LISTED: u8 = FILM | TUNE | PHOTO | OTHER;

/// 文件夹里可能有几万个文件，每个都要问，所以先把表排好。
static CLASSES: LazyLock<HashMap<&str, u8>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    let mut put = |e, bit: u8| *all.entry(e).or_default() |= bit;
    for (bit, parts) in [
        (FILM, VIDEO),
        (TUNE, SOUND),
        (PHOTO, PICTURE),
        (OTHER, PAPER),
        (OTHER, SPECIAL),
        (WRITING, TEXT),
        (COMPANION, LISTS),
    ] {
        for e in parts.iter().flat_map(|g| g.list.split_whitespace()) {
            put(e, bit);
        }
    }
    put(IMAGE, FILM);
    for e in WITH
        .split_whitespace()
        .chain(crate::subs::TYPES.iter().copied())
    {
        put(e, COMPANION);
    }
    all
});

fn extension(p: &Path) -> Option<String> {
    Some(p.extension()?.to_str()?.to_ascii_lowercase())
}

fn classes(p: &Path) -> u8 {
    let Some(e) = extension(p) else { return 0 };
    // VCD 上的影片，别的 .dat 不是。
    if e == "dat" && name(p).to_ascii_uppercase().starts_with("AVSEQ") {
        return FILM;
    }
    CLASSES.get(&*e).copied().unwrap_or(0)
}

pub fn is_media(p: &Path) -> bool {
    let c = classes(p);
    c & LISTED != 0 || c & (WRITING | COMPANION) == 0 && !is_text(p) && ariadne_read::knows(p)
}

pub fn is_text(p: &Path) -> bool {
    let c = classes(p);
    c & WRITING != 0 || c & LISTED == 0 && ariadne_read::is_code(p)
}

pub fn is_picture(p: &Path) -> bool {
    classes(p) & PHOTO != 0
}

pub fn is_sound(p: &Path) -> bool {
    classes(p) & TUNE != 0
}

pub fn is_midi(p: &Path) -> bool {
    let song = |list: &str, e: &str| list.split(' ').any(|x| x == e);
    extension(p).is_some_and(|e| song(SOUND[1].list, &e) || song(SOUND[6].list, &e))
}

pub fn is_lyrics(p: &Path) -> bool {
    extension(p).is_some_and(|e| e == "lrc")
}

/// 要不要当视频接着放：不是图，不是歌，也不是文档。
pub fn is_video(p: &Path) -> bool {
    match classes(p) {
        // 列出来的文件夹都是影碟。
        0 => p.is_dir(),
        c => c & FILM != 0,
    }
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

/// 隐藏的（系统自己放在文件夹里的 `desktop.ini` 也是），资源管理器不显示，这里也不列；
/// 资源管理器里设成显示的，只有系统自己的不列。
#[cfg(windows)]
fn is_hidden(e: &std::fs::DirEntry, shown: bool) -> bool {
    use std::os::windows::fs::MetadataExt;
    e.metadata().is_ok_and(|m| {
        let a = m.file_attributes();
        a & PRIVATE == PRIVATE || !shown && a & HIDDEN != 0
    })
}

#[cfg(windows)]
const HIDDEN: u32 = 0x2;
/// 既隐藏，又属于系统。
#[cfg(windows)]
const PRIVATE: u32 = HIDDEN | 0x4;

#[cfg(not(windows))]
fn is_hidden(e: &std::fs::DirEntry, _: bool) -> bool {
    e.file_name().as_encoded_bytes().starts_with(b".")
}

/// macOS 往 U 盘、网络盘里拷“照片.jpg”时，旁边还会放一个“._照片.jpg”，里面只有图标和标记，
/// 名字像图片，却打不开。
fn is_fork(dir: &Path, name: &str, names: &HashSet<String>) -> bool {
    let Some(of) = name.strip_prefix("._") else {
        return false;
    };
    names.contains(of) || {
        let mut b = [0; 4];
        let f = std::fs::File::open(dir.join(name));
        f.and_then(|mut f| f.read_exact(&mut b)).is_ok() && b == [0, 5, 0x16, 7]
    }
}

/// 一个文件夹里能打开的文件，照设置里说的排好了。列一次就够：换着看里面的哪一个，都从这里取。
pub struct Folder {
    all: Vec<PathBuf>,
    /// 正要看的那个还在文件夹里。
    pub real: bool,
}

impl Folder {
    /// 列出 `dir`；`own` 是正要看的那个，什么类型都算。会很慢（网络盘、几万个文件），
    /// 不要在界面的线程上做。
    pub fn read(dir: &Path, own: Option<&Path>) -> Folder {
        Folder::list(dir, own, shell::shows_hidden())
    }

    /// 只有它自己。
    pub fn alone(own: &Path) -> Folder {
        Folder {
            all: vec![own.to_path_buf()],
            real: own.exists(),
        }
    }

    fn list(dir: &Path, own: Option<&Path>, hidden: bool) -> Folder {
        let by = settings::now().sort;
        // 正看着的是一张影碟的文件夹，旁边的影碟也算。
        let discs = own.is_some_and(Path::is_dir);
        let list = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut v: Vec<Entry> = list
            .filter_map(|e| {
                let path = e.path();
                let folder = discs && e.file_type().is_ok_and(|t| t.is_dir());
                let wanted = Some(&*path) == own;
                let ours = match folder {
                    true => disc::is_folder(&path),
                    false => is_media(&path) || is_text(&path),
                };
                if !wanted && (!ours || is_hidden(&e, hidden)) {
                    return None;
                }
                let image = extension(&path).is_some_and(|e| e == IMAGE);
                if !wanted && (image && !disc::is_film(&path) || disc::is_index(&path)) {
                    return None;
                }
                // 列的时候已经知道是不是文件、多大、什么时候改的，只有链接要再问一次。
                let kind = e.file_type().ok()?;
                let about = if kind.is_symlink() {
                    std::fs::metadata(&path).ok()
                } else if Entry::asks(by) {
                    e.metadata().ok()
                } else {
                    None
                };
                let file = match &about {
                    Some(m) => m.is_file(),
                    None => kind.is_file(),
                };
                (wanted || file).then(|| Entry::new(path, about.as_ref()))
            })
            .collect();
        if v.iter().any(|e| name(&e.path).starts_with("._")) {
            let names: HashSet<String> = v.iter().map(|e| name(&e.path)).collect();
            v.retain(|e| Some(&*e.path) == own || !is_fork(dir, &name(&e.path), &names));
        }
        let lost = own.filter(|own| !v.iter().any(|e| e.path == *own));
        if let Some(own) = lost {
            v.push(Entry::read(own.to_path_buf(), by));
        }
        sort(&mut v, by);
        Folder {
            all: v.into_iter().map(|e| e.path).collect(),
            real: lost.is_none(),
        }
    }

    /// `path` 旁边的文件和它自己的位置；`path` 自己总在里面。走哪些听设置的。
    pub fn beside(&self, path: &Path) -> (Vec<PathBuf>, usize) {
        let near = settings::now().around == 1;
        let own = kind(path);
        let same = |p: &Path| {
            if own == 0 {
                is_text(p)
            } else {
                (is_media(p) || p.is_dir()) && (!near || kind(p) == own)
            }
        };
        let list = self.all.iter().filter(|p| *p == path || same(p));
        let v: Vec<PathBuf> = list.cloned().collect();
        let at = v.iter().position(|p| p == path).unwrap_or(0);
        (v, at)
    }

    pub fn has(&self, path: &Path) -> bool {
        self.all.iter().any(|p| p == path)
    }

    /// 打开这个文件夹时看哪些：能看能放的，文字不算；一个也没有，才看文字。
    pub fn shown(&self) -> impl Iterator<Item = &PathBuf> {
        let media = self.all.iter().any(|p| is_media(p));
        self.all.iter().filter(move |p| is_media(p) == media)
    }
}

/// 照设置里说的排。
pub fn arrange(v: Vec<PathBuf>) -> Vec<PathBuf> {
    arranged(v, settings::now().sort)
}

fn arranged(v: Vec<PathBuf>, by: u8) -> Vec<PathBuf> {
    let mut v: Vec<Entry> = v.into_iter().map(|p| Entry::read(p, by)).collect();
    sort(&mut v, by);
    v.into_iter().map(|e| e.path).collect()
}

/// 排的时候要看的。
struct Entry {
    path: PathBuf,
    time: Option<SystemTime>,
    size: u64,
}

impl Entry {
    /// 照这个排，要不要知道时间和大小。
    fn asks(by: u8) -> bool {
        matches!(by, 1 | 2)
    }

    fn new(path: PathBuf, about: Option<&Metadata>) -> Entry {
        Entry {
            time: about.and_then(|m| m.modified().ok()),
            size: about.map_or(0, Metadata::len),
            path,
        }
    }

    fn read(path: PathBuf, by: u8) -> Entry {
        let about = Entry::asks(by).then(|| std::fs::metadata(&path).ok());
        Entry::new(path, about.flatten().as_ref())
    }
}

/// 0 名字，1 新的在前，2 大的在前，3 类型；一样的再按名字。
fn sort(v: &mut [Entry], by: u8) {
    v.sort_by_cached_key(|e| Place::of(&name(&e.path)));
    match by {
        1 => v.sort_by_key(|e| Reverse(e.time)),
        2 => v.sort_by_key(|e| Reverse(e.size)),
        3 => v.sort_by_cached_key(|e| extension(&e.path).unwrap_or_default()),
        _ => {}
    }
}

pub fn name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 显示出来的名字；影碟里面的文件夹没有意义，说影碟的。
pub fn called(p: &Path) -> String {
    disc::name(p).unwrap_or_else(|| name(p))
}

/// 资源管理器里谁在前面：数字按大小比，文字照系统的语言（中文按拼音）。
pub fn natural(a: &str, b: &str) -> Ordering {
    Place::of(a).cmp(&Place::of(b))
}

/// 数字按大小比：第 2 集排在第 10 集前面。问不到系统时用。
pub fn by_digits(a: &str, b: &str) -> Ordering {
    // 开头那一串数字（前面的零不算），和剩下的。
    fn number(s: &str) -> (&str, &str) {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        (s[..end].trim_start_matches('0'), &s[end..])
    }
    let (mut x, mut y) = (a, b);
    loop {
        match (x.chars().next(), y.chars().next()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let ((m, p), (n, q)) = (number(x), number(y));
                let o = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if o != Ordering::Equal {
                    return o;
                }
                (x, y) = (p, q);
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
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
        let less = |a, b| {
            for order in [natural, by_digits] {
                assert_eq!(order(a, b), Ordering::Less, "{a} {b}");
                assert_eq!(order(b, a), Ordering::Greater, "{b} {a}");
            }
        };
        // 数一样大，写法差着前面的零：资源管理器让零多的在前，不看后面是什么。
        for (a, b) in [("7", "007a"), ("E1 b", "E01 c")] {
            assert_eq!(by_digits(a, b), Ordering::Less);
            #[cfg(windows)]
            assert_eq!(natural(a, b), Ordering::Greater);
        }
        less("a2", "a010");
        less("x01", "x1");
        less("a", "a0");
        less("9", "123456789012345678901234567890");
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
            let v = ["a.txt", "b.png", "c.jpg"].map(|n| dir.join(n));
            let v = arranged(v.into(), how);
            v.iter().map(|p| name(p)).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(by(0), "a.txt b.png c.jpg");
        assert_eq!(by(1), "a.txt c.jpg b.png");
        assert_eq!(by(2), "b.png c.jpg a.txt");
        assert_eq!(by(3), "c.jpg b.png a.txt");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn folders_are_listed_once() {
        let dir = std::env::temp_dir().join(format!("ariadne-folder-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("里面.png")).unwrap();
        for n in [
            "b10.png",
            "b9.png",
            "说明.txt",
            "片.mkv",
            "片.srt",
            "怪.zzz",
        ] {
            std::fs::write(dir.join(n), n).unwrap();
        }
        let names = |v: &[PathBuf]| v.iter().map(|p| name(p)).collect::<Vec<_>>().join(" ");
        let all = Folder::read(&dir, None);
        let shown: Vec<PathBuf> = all.shown().cloned().collect();
        assert_eq!(names(&shown), "b9.png b10.png 片.mkv");
        let (v, at) = all.beside(&dir.join("b10.png"));
        assert_eq!((&*names(&v), at), ("b9.png b10.png 片.mkv", 1));
        assert_eq!(names(&all.beside(&dir.join("说明.txt")).0), "说明.txt");
        // 正看着的那个，不认识的类型、已经不在了的都算。
        for n in ["怪.zzz", "没有.png"] {
            let own = dir.join(n);
            let all = Folder::read(&dir, Some(&own));
            assert!(all.has(&own));
            let (v, at) = all.beside(&own);
            assert_eq!((v.len(), &v[at]), (4, &own));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_explorer_hides_stays_out() {
        let dir = std::env::temp_dir().join(format!("ariadne-hidden-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, b) in [
            ("a.jpg", &b"x"[..]),
            ("._a.jpg", b"x"),
            ("._孤.jpg", &[0, 5, 0x16, 7, 0, 2]),
            ("._自己起的.jpg", b"\xff\xd8\xff"),
        ] {
            std::fs::write(dir.join(n), b).unwrap();
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create(true).attributes(HIDDEN);
            o.open(dir.join("b.jpg")).unwrap();
        }
        let names = |own: Option<&str>, hidden| {
            let own = own.map(|n| dir.join(n));
            let all = Folder::list(&dir, own.as_deref(), hidden).all;
            let mut all: Vec<String> = all.iter().map(|p| name(p)).collect();
            all.sort();
            all.join(" ")
        };
        let windows = cfg!(windows);
        if windows {
            assert_eq!(names(None, false), "._自己起的.jpg a.jpg");
            assert_eq!(names(None, true), "._自己起的.jpg a.jpg b.jpg");
        }
        // 就是要看它的，什么样都算。
        assert!(names(Some("._a.jpg"), false).starts_with("._a.jpg"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn folders_of_text_open_too() {
        let dir = std::env::temp_dir().join(format!("ariadne-texts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shown = || {
            let all = Folder::read(&dir, None);
            all.shown().map(|p| name(p)).collect::<Vec<_>>().join(" ")
        };
        std::fs::write(dir.join("怪.zzz"), "").unwrap();
        // Windows 自己放的不算：里面没有能打开的，就照实说没有。
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create(true).attributes(PRIVATE);
            o.open(dir.join("desktop.ini")).unwrap();
        }
        assert_eq!(shown(), "");
        for n in ["第10章.txt", "第2章.txt", "main.rs"] {
            std::fs::write(dir.join(n), "").unwrap();
        }
        assert_eq!(shown(), "main.rs 第2章.txt 第10章.txt");
        // 有能看能放的，还是看它们。
        std::fs::write(dir.join("图.png"), "").unwrap();
        assert_eq!(shown(), "图.png");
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
                .all(|e| classes(&Path::new("x").with_extension(e)) & LISTED == 0)
        );
        assert!(is_text(Path::new("x/main.rs")) && is_text(Path::new("x/a.TXT")));
        assert!(!is_text(Path::new("x/a.ts")) && !is_text(Path::new("x/a.srt")));
    }
}
