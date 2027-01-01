//! 编辑：Ariadne 自己不改任何文件，只替用户打开对应的编辑软件，把文件交给它。
//!
//! 交给谁，按这个顺序定：
//!
//! 1. 用户给这种格式指定过的（存在设置里，见 [`Settings::editors`]）；
//! 2. 这台电脑上装着的、专门编辑这种内容的软件（[`CRAFTS`]，在前的优先）；
//! 3. Windows 给这种格式登记了“编辑”的软件。
//!
//! 都没有就不猜：播放器、看图软件也登记在“打开方式”里，替用户打开一个改不了文件的程序，
//! 不如列出来让用户挑一次。

use std::collections::HashSet;
use std::path::Path;

use ariadne_lang::Key;
use serde::{Deserialize, Serialize};

use crate::files;
use crate::settings::Settings;

/// 一个程序。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Program {
    /// 界面上叫什么。
    pub name: String,
    /// 程序文件在哪儿；商店里装的，也可能是系统给它的编号。
    pub path: String,
}

/// 这台电脑上能打开一种格式的程序。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// 能编辑的在前。
    pub all: Vec<Program>,
    /// 前几个是能编辑的。
    pub sure: usize,
}

/// 一类内容用哪些软件编辑，写的是程序文件的名字，不带 `.exe`；名字后面还跟着版本号的也算。
struct Craft {
    /// 哪些扩展名，两头和中间都有空格。
    list: &'static str,
    tools: &'static [&'static str],
}

const PHOTO: &[&str] = &[
    "photoshop",
    "affinity",
    "photo",
    "gimp",
    "krita",
    "paintdotnet",
    "clipstudiopaint",
    "sai2",
    "sai",
    "medibangpaintpro",
    "corelpp",
    "paint shop pro",
    "photoscapex",
    "xiuxiu",
    "aseprite",
    "mspaint",
];

const RAW: &[&str] = &[
    "lightroom",
    "captureone",
    "capture one",
    "dxo photolab",
    "darktable",
    "rawtherapee",
    "photoshop",
    "affinity",
    "photo",
];

const VECTOR: &[&str] = &[
    "illustrator",
    "affinity",
    "designer",
    "inkscape",
    "coreldrw",
    "figma",
    "boxy-svg",
];

const VIDEO: &[&str] = &[
    "adobe premiere pro",
    "resolve",
    "vegas",
    "afterfx",
    "edius",
    "capcut",
    "jianyingpro",
    "wondershare filmora",
    "kdenlive",
    "shotcut",
    "openshot-qt",
    "aviutl",
    "microsoft clipchamp",
    "losslesscut",
    "avidemux",
    "virtualdub",
];

const SOUND: &[&str] = &[
    "adobe audition",
    "audacity",
    "reaper",
    "cubase",
    "studio one",
    "fl64",
    "ableton live",
    "goldwave",
    "ocenaudio",
    "wavosaur",
    "mp3tag",
];

const SCORE: &[&str] = &[
    "musescore",
    "cubase",
    "studio one",
    "reaper",
    "fl64",
    "ableton live",
    "cakewalk",
    "domino",
    "sekaiju",
    "sibelius",
    "finale",
];

const PDF: &[&str] = &[
    "acrobat",
    "foxitpdfeditor",
    "foxitphantompdf",
    "pdfxedit",
    "pdfelement",
    "masterpdfeditor",
    "wpspdf",
];

const LETTER: &[&str] = &[
    "winword",
    "wps",
    "swriter",
    "soffice",
    "desktopeditors",
    "textmaker",
    "wordpad",
];

const SHEET: &[&str] = &[
    "excel",
    "et",
    "scalc",
    "soffice",
    "desktopeditors",
    "planmaker",
];

const SLIDES: &[&str] = &[
    "powerpnt",
    "wpp",
    "simpress",
    "soffice",
    "desktopeditors",
    "presentations",
];

const DRAWN: &[&str] = &["sdraw", "soffice"];

const BOOK: &[&str] = &["sigil", "ebook-edit"];

const CODE: &[&str] = &[
    "code",
    "cursor",
    "windsurf",
    "vscodium",
    "zed",
    "sublime_text",
    "notepad++",
    "notepad--",
    "emeditor",
    "uedit64",
    "editplus",
    "gvim",
    "nvim-qt",
    "runemacs",
    "notepad",
];

const NOTES: &[&str] = &["typora", "marktext", "obsidian"];

const TEX: &[&str] = &["texstudio", "texworks", "texmaker", "winedt"];

const PAGES: &[&str] = &["dreamweaver"];

const DATA: &[&str] = &[
    "db browser for sqlite",
    "sqlitestudio",
    "dbeaver",
    "navicat",
];

const BINARY: &str = " sqlite sqlite3 db3 dbf parquet feather arrow \
sav zsav por dta sas7bdat xpt rds rda rdata \
evtx evt pcap pcapng cap ttyrec cer crt der p7b p7c crl safetensors gguf onnx pt pth ckpt pkl pickle joblib bson cbor msgpack ans ice cia xb adf idf tnd bam wkb spa spg brml bcif mmtf prism ";

const MODEL: &[&str] = &[
    "blender",
    "maya",
    "3dsmax",
    "cinema 4d",
    "zbrush",
    "rhino",
    "sketchup",
    "meshlab",
    "meshmixer",
    "3dbuilder",
];

const PART: &[&str] = &[
    "sldworks",
    "fusion360",
    "freecad",
    "rhino",
    "inventor",
    "solid edge",
];

/// 切片软件。
const SLICER: &[&str] = &[
    "prusa-slicer",
    "prusaslicer",
    "bambu",
    "orca",
    "cura",
    "superslicer",
    "simplify3d",
    "ideamaker",
];

/// 光固化打印的切片软件。
const RESIN: &[&str] = &[
    "chitubox",
    "lychee",
    "photonworkshop",
    "photon workshop",
    "satellite",
    "uvtools",
];

/// 绣花软件。
const STITCH: &[&str] = &[
    "wilcom",
    "hatch",
    "embrilliance",
    "pe-design",
    "pedesign",
    "inkscape",
];

const CLOUD: &[&str] = &["cloudcompare", "recap", "meshlab"];

const PLAN: &[&str] = &[
    "acad",
    "acadlt",
    "zwcad",
    "gcad",
    "bricscad",
    "draftsight",
    "librecad",
    "qcad",
];

const MAP: &[&str] = &[
    "arcgispro",
    "qgis",
    "qgis-bin",
    "qgis-ltr-bin",
    "josm",
    "googleearth",
];

const FONT: &[&str] = &[
    "fontlab",
    "fontcreator",
    "fontforge",
    "birdfont",
    "highlogic fontcreator",
];

const MAIL: &[&str] = &["outlook", "olk", "thunderbird", "emclient", "foxmail"];

const SCAN: &[&str] = &["fiji", "imagej", "slicer", "itk-snap"];

/// 从上往下，头一个对上的算数；一种格式可以写在几行里，后面几行的接在后面。
const CRAFTS: &[Craft] = &[
    craft(" svg svgz ", VECTOR),
    craft(" svg ", CODE),
    craft(
        " ai eps ps cdr cdt cmx cgm emf wmf emz wmz afdesign ",
        VECTOR,
    ),
    craft(" kra ora ", &["krita"]),
    craft(" xcf ", &["gimp"]),
    craft(" ase aseprite ", &["aseprite"]),
    craft(" pdn ", &["paintdotnet"]),
    craft(" pspimage ", &["paint shop pro"]),
    craft(" afphoto ", &["affinity", "photo"]),
    craft(" afpub af ", &["affinity"]),
    craft(
        " psd psb ",
        &["photoshop", "affinity", "photo", "gimp", "krita"],
    ),
    craft(
        " dng cr2 cr3 crw nef nrw arw sr2 srf raf orf rw2 pef srw 3fr fff iiq dcr kdc mef mos mrw \
erf rwl x3f ",
        RAW,
    ),
    craft(" mid midi kar rmi ", SCORE),
    craft(" vsqx vsq vpr ", &["vocaloid"]),
    craft(" ust ", &["utau"]),
    craft(" ustx ust ", &["openutau"]),
    craft(" svp s5p ", &["synthesizer v", "synthv"]),
    craft(" ccs ccst ", &["cevio"]),
    craft(" ust ustx rtttl rtx imy ", CODE),
    craft(
        " musicxml mxl ",
        &["musescore", "sibelius", "finale", "dorico"],
    ),
    craft(
        " gp gp3 gp4 gp5 gtp ",
        &["guitarpro", "guitar pro", "tuxguitar", "musescore"],
    ),
    craft(" mscz mscx ", &["musescore"]),
    craft(" als ", &["ableton"]),
    craft(" rpp ", &["reaper"]),
    craft(" flp ", &["fl64", "fl studio"]),
    craft(" mmp mmpz ", &["lmms"]),
    craft(" aup3 aup ", &["audacity"]),
    craft(
        " mod s3m xm it 669 far med mtm okt stm ult ",
        &["openmpt", "milkytracker", "renoise", "schismtracker"],
    ),
    craft(" pdf ", PDF),
    craft(
        " docx doc docm dotx dotm dot wps wpt rtf odt ott oth odm fodt sxw stw sxg ",
        LETTER,
    ),
    craft(" hwp hwpx hwt hwtx ", &["hwp", "hword", "hancom"]),
    craft(
        " uof uot uos uop ",
        &["wps", "et", "wpp", "yozo", "soffice", "swriter"],
    ),
    craft(
        " wpd wp wp4 wp5 wp6 ",
        &["wpwin", "wordperfect", "swriter", "soffice"],
    ),
    craft(" wri ", &["swriter", "soffice"]),
    craft(" abw zabw ", &["abiword", "swriter", "soffice"]),
    craft(
        " xlsx xls xlsm xlsb xltx xltm xlam xlt xla et ett ods ots fods sxc stc csv tsv slk dif ",
        SHEET,
    ),
    craft(" gnumeric ", &["gnumeric", "scalc", "soffice"]),
    // 现在的 Excel 已经不认这些。
    craft(
        " wks wk1 wk3 wk4 123 wq1 wq2 wb1 wb2 wb3 qpw xlr wdb ",
        &["qpw", "scalc", "soffice", "desktopeditors"],
    ),
    craft(
        " csv tsv m3u m3u8 pls xspf wpl zpl asx wax wvx wmx ram dpl mpcpl aimppl4 kpl b4s cue ",
        CODE,
    ),
    craft(
        " pgn ",
        &["scid", "chessbase", "arena", "lucaschess", "en croissant"],
    ),
    craft(
        " sgf ",
        &["sabaki", "multigo", "drago", "lizzie", "katrain"],
    ),
    craft(
        " kif kifu ki2 ki2u csa ",
        &["shogigui", "shogidokoro", "kifuw"],
    ),
    craft(" xqf ", &["xqstudio", "ccbridge"]),
    craft(
        " pgn sgf kif kifu ki2 ki2u csa gib ngf ugi fen epd enex ",
        CODE,
    ),
    craft(" ggb ", &["geogebra"]),
    craft(" cdxml cdx ", &["chemdraw", "marvinsketch"]),
    craft(" cdxml ", CODE),
    craft(
        " schem schematic litematic mcstructure nbt ",
        &[
            "amulet",
            "mcedit",
            "nbtexplorer",
            "nbt studio",
            "blockbench",
        ],
    ),
    craft(" eml msg emlx oft ics vcs vcf vcard ", MAIL),
    craft(" xmind ", &["xmind"]),
    craft(" xopp xoj ", &["xournal"]),
    craft(
        " fdx fountain spmd fadein highland celtx ",
        &["final draft", "fade in", "trelby", "beat", "celtx"],
    ),
    craft(" fdx fountain spmd ", CODE),
    craft(" rmd qmd ", &["rstudio", "positron"]),
    craft(" rmd qmd jmd ", CODE),
    craft(" mlx ", &["matlab"]),
    craft(" nb cdf ", &["mathematica", "wolfram"]),
    craft(" scrivx ", &["scrivener"]),
    craft(
        " odb ",
        &["libreoffice base", "openoffice base", "libreoffice"],
    ),
    craft(" mmap mmat ", &["mindmanager"]),
    craft(" emmx ", &["mindmaster", "edrawmind"]),
    craft(" eddx ", &["edrawmax"]),
    craft(" mdp ", &["medibangpaintpro", "medibang", "firealpaca"]),
    craft(" mm ", &["freeplane", "freemind"]),
    craft(" mm opml km ics vcf eml ", CODE),
    craft(
        " pptx ppt pptm ppsx ppsm pps potx potm pot thmx dps dpt odp otp fodp sxi sti ",
        SLIDES,
    ),
    craft(" odg otg fodg odf sxd std sxm ", DRAWN),
    craft(" epub azw3 kfx ", BOOK),
    craft(" md markdown mdown mkd ", NOTES),
    craft(" tex ltx latex bib ", TEX),
    craft(" lyx ", &["lyx"]),
    craft(" html htm xhtml ", PAGES),
    craft(" sqlite sqlite3 db3 ", DATA),
    craft(" sav zsav por ", &["spss", "pspp"]),
    craft(" dta ", &["stata"]),
    craft(" sas7bdat xpt ", &["jmp"]),
    craft(" pzfx prism pzf ", &["prism"]),
    craft(" opj ", &["origin", "origin64", "originpro", "labplot"]),
    craft(" rds rda rdata ", &["rstudio", "positron"]),
    craft(" gpkg e00 wkb citygml cityjson ", MAP),
    craft(" qgs qgz ", &["qgis"]),
    craft(" step stp iges igs brep brp sat sab smt smb ", PART),
    craft(" fcstd ", &["freecad"]),
    craft(" sldprt sldasm slddrw ", &["sldworks"]),
    craft(" ipt iam idw ", &["inventor"]),
    craft(" psm ", &["solid edge", "edge"]),
    craft(" f3d ", &["fusion360"]),
    craft(" catpart catproduct catdrawing ", &["cnext", "catia"]),
    craft(" max ", &["3dsmax"]),
    craft(" rvt rfa ", &["revit"]),
    craft(" indd indt idml idms ", &["indesign"]),
    craft(" sla ", &["scribus"]),
    craft(" apkg colpkg ", &["anki"]),
    craft(" sdocx ", &["samsung notes", "samsungnotes"]),
    craft(" pcap pcapng cap ", &["wireshark"]),
    craft(" onnx ", &["netron"]),
    craft(" ged gedcom ", &["gramps", "ancestris"]),
    craft(" eaf ", &["elan"]),
    craft(" textgrid ", &["praat"]),
    craft(" po mo gmo ", &["poedit", "virtaal", "lokalize", "omegat"]),
    craft(
        " xlf xliff sdlxliff mqxliff mxliff tmx ",
        &[
            "poedit",
            "sdltradosstudio",
            "trados",
            "memoq",
            "omegat",
            "virtaal",
        ],
    ),
    craft(" resx resw ", &["devenv", "resxresourcemanager"]),
    craft(" resx resw strings ", CODE),
    craft(
        " ris enw nbib ciw ",
        &["zotero", "endnote", "mendeley", "jabref"],
    ),
    craft(" icml ", &["incopy", "indesign"]),
    craft(" xd ", &["adobe xd", "xd"]),
    craft(" icl ", &["icofx", "axialis", "greenfish"]),
    craft(
        " dst dsb dsz pes pec jef sew vp3 hus shv xxx exp pcs pcq u01 emd 10o stx phb phc csd ",
        STITCH,
    ),
    craft(
        " stl obj ply gltf glb 3mf off dae zae fbx abc bvh usd usda usdc usdz splat spz 3ds 3dm wrl wrz vrml x3d x3dz \
x3dv x3dvz iv amf drc lwo ac3d acc vox vrm md2 md3 mdl smd md5mesh md5anim iqm psk pskx psa b3d mdx ms3d \
ogex nff irrmesh q3o q3s cob ter csm lws ",
        MODEL,
    ),
    craft(
        " pmx pmd ",
        &["pmxeditor", "pmxe", "mikumikudance", "blender"],
    ),
    craft(" gcode gco bgcode 3mf ", SLICER),
    craft(" gcode gco ngc tap cnc ", CODE),
    craft(" sl1 sl1s ", &["prusa-slicer", "prusaslicer", "uvtools"]),
    craft(" ctb cbddlp photon goo prz cws ", RESIN),
    craft(" lbrn lbrn2 ", &["lightburn"]),
    craft(" msh ", &["gmsh"]),
    craft(" inp ", &["abaqus"]),
    craft(" nas ", &["patran", "femap", "hypermesh"]),
    craft(" k ", &["lsprepost", "ls-prepost", "hypermesh"]),
    craft(" unv ", &["salome", "gmsh"]),
    craft(" twb twbx ", &["tableau"]),
    craft(" qb ", &["qubicle"]),
    craft(" gox ", &["goxel", "blender"]),
    craft(" blend ", &["blender"]),
    craft(" ma ", &["maya"]),
    craft(" fla xfl ", &["adobe animate", "animate"]),
    craft(" grd ", &["surfer"]),
    craft(" pdbqt pqr cml ", &["avogadro", "pymol", "chimerax", "vmd"]),
    craft(" vasp cif ", &["vesta"]),
    craft(" gjf ", &["gview", "gaussview", "avogadro"]),
    craft(" res ", &["olex2", "shelxle"]),
    craft(
        " msh inp nas k cdb unv su2 pdbqt pqr cml vasp gjf res ",
        CODE,
    ),
    craft(
        " pws pw0 pwx dl2p pwmo pwma pwms pwmx pmx2 pwmb pmsq pm3 pm3m pm3r pm3n pm4n pm5 pm5s m5sp px6s ",
        RESIN,
    ),
    craft(" las laz pcd xyz e57 ", CLOUD),
    craft(" dwg dxf dwt dws ", PLAN),
    craft(" dwf dwfx ", &["designreview"]),
    craft(" dgn ", &["ustation", "microstation", "powerdraft"]),
    craft(" gds ", &["klayout"]),
    craft(" cube 3dl spi1d spi3d vlt cdl ccc clf ", &["resolve"]),
    craft(" cube 3dl spi1d spi3d vlt cdl ccc clf ", CODE),
    craft(" edl fcpxml otio ", &["resolve", "adobe premiere pro"]),
    craft(" mlt ", &["shotcut"]),
    craft(" kdenlive ", &["kdenlive"]),
    craft(" ldtk ", &["ldtk"]),
    craft(" tmj tmx ", &["tiled"]),
    craft(" ldtk tmj cast ", CODE),
    craft(" xges ", &["pitivi"]),
    craft(" prproj ", &["adobe premiere pro"]),
    craft(" aep aepx ", &["afterfx"]),
    craft(" osp ", &["openshot-qt"]),
    craft(" tscproj ", &["camtasiastudio", "camtasia"]),
    craft(
        " edl fcpxml otio mlt kdenlive xges osp tscproj wlmp aepx ",
        CODE,
    ),
    craft(" abr csh acb aco ", &["photoshop", "affinity", "photo"]),
    craft(" kpp ", &["krita"]),
    craft(" gpl pal ", &["gimp", "inkscape", "krita"]),
    craft(" gpl ", CODE),
    craft(
        " kicad_pcb brd kicad_sch sch kicad_sym kicad_mod ",
        &["kicad", "pcbnew", "eeschema"],
    ),
    craft(" brd sch lbr ", &["eagle", "fusion360"]),
    craft(" asc asy ", &["ltspice"]),
    craft(" ans ice cia xb adf idf tnd ", &["pablodraw", "moebius"]),
    craft(" bbmodel ", &["blockbench"]),
    craft(" pcbdoc schdoc pcblib schlib ", &["altium", "circuitmaker"]),
    craft(" epro epro2 elibz elibz2 ", &["lceda", "easyeda"]),
    craft(" vsd vsdx vdx ", &["visio"]),
    craft(" drawio ", &["draw.io"]),
    craft(" bpmn dmn ", &["camunda modeler"]),
    craft(" mpp mpt mpx ", &["winproj", "projectlibre"]),
    craft(" gan ", &["ganttproject"]),
    craft(
        " kml kmz gpx shp geojson topojson osm pbf fgb gml wkt ",
        MAP,
    ),
    craft(
        " kml gpx geojson topojson osm gml wkt czml qgs gltf obj drawio excalidraw tldr dia bpmn dmn graphml gexf ",
        CODE,
    ),
    craft(" ttf otf ttc otc woff woff2 pfb pfa sfd glif ufoz ", FONT),
    craft(" sfd glyphs glif ttx ", CODE),
    craft(" dcm nii nrrd mha mhd lif nd2 lsm oif oib zvi ", SCAN),
    craft(" jdx dx jcamp xrdml xy xye chi s1p s2p s3p s4p ", CODE),
    craft(
        " nwk newick treefile contree nex nexus nxs ",
        &["figtree", "dendroscope", "mesquite"],
    ),
    craft(" nwk newick treefile contree nex nexus nxs ", CODE),
];

const fn craft(list: &'static str, tools: &'static [&'static str]) -> Craft {
    Craft { list, tools }
}

const NONE: &str = " iso udf ifo mpls xmi hmi hmp mus svga pag rmdoc note ttyrec ";

/// 编辑这种格式的软件，在前的优先。`ext` 要小写。
fn tools(ext: &str) -> Vec<&'static str> {
    let word = format!(" {ext} ");
    let mut v: Vec<&str> = CRAFTS
        .iter()
        .filter(|c| c.list.contains(&word))
        .flat_map(|c| c.tools)
        .copied()
        .collect();
    let p = std::path::PathBuf::from(format!("a.{ext}"));
    let rest: &[&str] = if files::is_text(&p) {
        // 数据库这些不是文字，用文本编辑器改会改坏。
        if BINARY.contains(&word) { &[] } else { CODE }
    } else if !v.is_empty() {
        &[]
    } else if NONE.contains(&word) {
        // 影碟是一整张盘，剪辑软件打不开；老游戏的音乐，作曲软件也不认。
        &[]
    } else if files::is_picture(&p) {
        PHOTO
    } else if files::is_video(&p) {
        VIDEO
    } else if files::is_sound(&p) {
        SOUND
    } else {
        &[]
    };
    v.extend(rest);
    let mut seen = HashSet::new();
    v.retain(|t| seen.insert(*t));
    v
}

/// 是不是表里的这个软件：`gimp-2.10.exe`、`MuseScore4.exe` 也算，`photos.exe` 不算 `photo`。
fn is_tool(p: &Program, tool: &str) -> bool {
    // 商店里的有些没有程序文件，只有名字。
    if p.name.to_lowercase() == tool {
        return true;
    }
    let file = file_name(&p.path);
    let stem = file.strip_suffix(".exe").unwrap_or(&file);
    stem.strip_prefix(tool)
        .is_some_and(|rest| !rest.starts_with(char::is_alphabetic))
}

/// 一种格式的扩展名，小写；没有扩展名的是空的。
pub fn ext(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// 在前面的是能编辑的，按表里的先后；`edit` 是系统登记了“编辑”的那个。
fn sorted(ext: &str, all: Vec<Program>, edit: Option<Program>) -> Found {
    let tools = tools(ext);
    let mut ranked: Vec<(usize, Program)> = Vec::new();
    let edit_at = tools.len();
    for (p, usual) in all
        .into_iter()
        .map(|p| (p, usize::MAX))
        .chain(edit.map(|p| (p, edit_at)))
    {
        let rank = tools.iter().position(|t| is_tool(&p, t));
        let rank = rank.unwrap_or(usual);
        match ranked.iter_mut().find(|(_, o)| same(o, &p)) {
            Some((old, _)) => *old = rank.min(*old),
            None => ranked.push((rank, p)),
        }
    }
    ranked.sort_by_key(|(r, _)| *r);
    Found {
        sure: ranked.iter().take_while(|(r, _)| *r < usize::MAX).count(),
        all: ranked.into_iter().map(|(_, p)| p).collect(),
    }
}

/// 同一个程序：位置一样。更新过的商店程序换了文件夹，就看名字。
pub fn same(a: &Program, b: &Program) -> bool {
    a.path.eq_ignore_ascii_case(&b.path)
        || !a.name.is_empty() && a.name == b.name && file_name(&a.path) == file_name(&b.path)
}

fn file_name(path: &str) -> String {
    let n = path.rsplit(['\\', '/']).next().unwrap_or(path);
    n.to_lowercase()
}

impl Found {
    /// 不问用户就能定下来的那个。
    pub fn best(&self) -> Option<&Program> {
        self.all.first().filter(|_| self.sure > 0)
    }
}

/// 给这个格式指定过的；没有单独指定的代码文件，跟着 `txt`。
pub fn chosen<'a>(s: &'a Settings, ext: &str) -> Option<&'a Program> {
    let own = s.editors.get(ext);
    own.or_else(|| {
        let listed = SORTS.iter().any(|t| t.exts().any(|e| e == ext));
        let code = !listed && ariadne_read::is_code(Path::new(&format!("a.{ext}")));
        code.then(|| s.editors.get("txt")).flatten()
    })
}

/// 设置里的一行：一起指定编辑软件的几种格式。
pub struct Sort {
    pub group: Key,
    pub name: Key,
    lists: [&'static str; 4],
    /// 归别的行管的。
    but: &'static str,
}

const fn sort(group: Key, name: Key, [a, b, c]: [&'static str; 3]) -> Sort {
    Sort {
        group,
        name,
        lists: [a, b, c, ""],
        but: "",
    }
}

/// 设置里从上到下的每一行。编辑软件认的种类和“打开方式”里分的不一样：矢量图和照片不用同一个，
/// PDF 和 Word 也不用同一个。
pub const SORTS: &[Sort] = {
    use files::{PAPER, PICTURE, SOUND, SPECIAL, TEXT, VIDEO};
    &[
        Sort {
            lists: [VIDEO[0].list, VIDEO[1].list, VIDEO[2].list, VIDEO[3].list],
            ..sort(key!("视频和音频"), key!("视频"), [""; 3])
        },
        Sort {
            lists: [SOUND[0].list, SOUND[2].list, SOUND[3].list, SOUND[4].list],
            ..sort(key!("视频和音频"), key!("音频"), [""; 3])
        },
        sort(key!("视频和音频"), Key("MIDI"), [SOUND[1].list, "", ""]),
        sort(
            key!("视频和音频"),
            key!("模块音乐"),
            [SOUND[5].list, "", ""],
        ),
        sort(
            key!("视频和音频"),
            key!("歌声合成工程和铃声"),
            [SOUND[6].list, "", ""],
        ),
        sort(key!("视频和音频"), key!("乐谱"), [SOUND[7].list, "", ""]),
        sort(
            key!("视频和音频"),
            key!("音乐制作工程"),
            [SOUND[8].list, "", ""],
        ),
        Sort {
            but: " svg ",
            ..sort(
                key!("图片"),
                key!("图片"),
                [PICTURE[0].list, PICTURE[4].list, ""],
            )
        },
        sort(key!("图片"), key!("相机 RAW"), [PICTURE[1].list, "", ""]),
        sort(key!("图片"), key!("设计文件"), [PICTURE[2].list, "", ""]),
        sort(
            key!("图片"),
            key!("矢量图"),
            [" svg ", " ai eps ps ", PICTURE[3].list],
        ),
        sort(key!("文档和电子书"), Key("PDF"), [" pdf ", "", ""]),
        sort(
            key!("文档和电子书"),
            key!("文字文档"),
            [PAPER[2].list, "", ""],
        ),
        sort(key!("文档和电子书"), key!("表格"), [PAPER[3].list, "", ""]),
        sort(
            key!("文档和电子书"),
            key!("幻灯片"),
            [PAPER[4].list, "", ""],
        ),
        sort(
            key!("文档和电子书"),
            key!("电子书"),
            [PAPER[1].list, "", ""],
        ),
        sort(
            key!("文档和电子书"),
            key!("笔记、出版物和项目"),
            [PAPER[5].list, "", ""],
        ),
        sort(
            key!("文档和电子书"),
            key!("其他文档"),
            [PAPER[6].list, " xps oxps ofd caj djvu djv ", ""],
        ),
        sort(
            key!("文档和电子书"),
            key!("邮件、日历和名片"),
            [PAPER[7].list, "", ""],
        ),
        sort(
            key!("文档和电子书"),
            key!("思维导图"),
            [PAPER[8].list, "", ""],
        ),
        sort(key!("文档和电子书"), key!("棋谱"), [PAPER[9].list, "", ""]),
        Sort {
            but: " csv tsv ",
            ..sort(
                key!("文本和数据"),
                key!("文本和代码"),
                [TEXT[0].list, TEXT[1].list, ""],
            )
        },
        sort(key!("文本和数据"), key!("CSV 数据"), [" csv tsv ", "", ""]),
        sort(key!("文本和数据"), key!("网页"), [TEXT[2].list, "", ""]),
        sort(
            key!("文本和数据"),
            key!("数据库和数据表"),
            [TEXT[3].list, TEXT[4].list, ""],
        ),
        sort(
            key!("文本和数据"),
            key!("翻译文件和文献题录"),
            [TEXT[5].list, "", ""],
        ),
        sort(
            key!("文本和数据"),
            key!("日志、证书和其他数据"),
            [TEXT[6].list, "", ""],
        ),
        sort(
            key!("文本和数据"),
            key!("终端录像"),
            [VIDEO[4].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("三维模型"),
            [SPECIAL[0].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("Flash 动画"),
            [SPECIAL[1].list, "", ""],
        ),
        sort(key!("专业文件"), key!("点云"), [SPECIAL[2].list, "", ""]),
        sort(
            key!("专业文件"),
            key!("分子和晶体"),
            [SPECIAL[3].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("图纸和图表"),
            [SPECIAL[4].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("地图和轨迹"),
            [SPECIAL[5].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("文件类型", "字体"),
            [SPECIAL[6].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("医学、天文和显微镜数据"),
            [SPECIAL[7].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("打印和加工路径"),
            [SPECIAL[8].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("绣花图案"),
            [SPECIAL[9].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("矢量动画"),
            [SPECIAL[10].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("查找表和色彩配置"),
            [SPECIAL[11].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("笔刷、渐变和色板"),
            [SPECIAL[12].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("剪辑工程"),
            [SPECIAL[13].list, "", ""],
        ),
        sort(
            key!("专业文件"),
            key!("游戏地图"),
            [SPECIAL[14].list, "", ""],
        ),
    ]
};

/// 设置里这一行现在用什么。
#[derive(Debug, PartialEq, Eq)]
pub enum Now<'a> {
    /// 都没指定。
    Auto,
    One(&'a Program),
    /// 几种格式指定的不一样。
    Mixed,
}

impl Sort {
    /// 有哪些扩展名，常见的在前。
    pub fn exts(&self) -> impl Iterator<Item = &'static str> {
        let but = self.but;
        self.lists
            .into_iter()
            .flat_map(str::split_whitespace)
            .filter(move |e| !but.split_whitespace().any(|b| b == *e))
    }

    /// 靠哪几种格式问系统有什么程序。
    pub fn asks(&self) -> impl Iterator<Item = &'static str> {
        self.exts().take(3)
    }

    pub fn now<'a>(&self, s: &'a Settings) -> Now<'a> {
        let mut all = self.exts().map(|e| s.editors.get(e));
        let first = all.next().flatten();
        match (all.all(|p| p == first), first) {
            (false, _) => Now::Mixed,
            (true, None) => Now::Auto,
            (true, Some(p)) => Now::One(p),
        }
    }

    /// 整行一起指定；`None` 是还让它自己选。
    pub fn set(&self, s: &mut Settings, p: Option<&Program>) {
        for e in self.exts() {
            match p {
                Some(p) => s.editors.insert(e.to_owned(), p.clone()),
                None => s.editors.remove(e),
            };
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;

    pub fn find(_: &str) -> Found {
        Found::default()
    }

    pub fn hand(p: &Program, file: &Path) -> Result<(), String> {
        std::process::Command::new(&p.path)
            .arg(file)
            .spawn()
            .map(drop)
            .map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::sync::OnceLock;

    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
        CoUninitialize, IDataObject,
    };
    use windows::Win32::UI::Shell::{
        ASSOC_FILTER_NONE, ASSOC_FILTER_RECOMMENDED, ASSOCF, ASSOCF_INIT_BYEXENAME,
        ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_EXECUTABLE,
        ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW, BHID_DataObject, IAssocHandler, IShellItem,
        SHAssocEnumHandlers, SHCreateItemFromParsingName, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, PWSTR, w};

    use super::*;

    /// 这个线程上的 COM，用完就关。
    struct Com;

    impl Com {
        fn start() -> Option<Com> {
            // SAFETY: 没有别的前提；成功一次，`Drop` 里就关一次。
            let r =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            r.is_ok().then_some(Com)
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: 和 `start` 里成功的那一次成对，在同一个线程上。
            unsafe { CoUninitialize() };
        }
    }

    /// 系统分配的字符串：抄下来，还给系统。
    fn take(s: windows::core::Result<PWSTR>) -> String {
        let Ok(s) = s else { return String::new() };
        if s.is_null() {
            return String::new();
        }
        // SAFETY: 系统刚给的，以零结尾。
        let text = unsafe { s.to_string() }.unwrap_or_default();
        // SAFETY: 这一块由系统用 `CoTaskMemAlloc` 分配，只在这里还一次。
        unsafe { CoTaskMemFree(Some(s.0 as *const _)) };
        text
    }

    /// “打开方式”里给一种格式列出来的；`all` 是连不推荐的也要，那里面什么程序都有。
    fn handlers(ext: &str, all: bool) -> Vec<(Program, IAssocHandler)> {
        let ext = HSTRING::from(format!(".{ext}"));
        let which = if all {
            ASSOC_FILTER_NONE
        } else {
            ASSOC_FILTER_RECOMMENDED
        };
        // SAFETY: 扩展名以零结尾；COM 已经在这个线程上开着。
        let Ok(list) = (unsafe { SHAssocEnumHandlers(&ext, which) }) else {
            return Vec::new();
        };
        let mut v = Vec::new();
        loop {
            let mut one = [None];
            // SAFETY: 数组有一格，正好放一个。
            let r = unsafe { list.Next(&mut one, None) };
            let (Ok(()), [Some(h)]) = (r, one) else {
                return v;
            };
            let p = Program {
                // SAFETY: 接口还在；得到的字符串由 `take` 还掉。
                name: take(unsafe { h.GetUIName() }),
                // SAFETY: 同上。
                path: take(unsafe { h.GetName() }),
            };
            if !p.path.is_empty() && !p.name.is_empty() {
                v.push((p, h));
            }
        }
    }

    /// 登记过的所有程序。对哪种格式问都一样，问一次就够。
    fn every() -> &'static [Program] {
        static EVERY: OnceLock<Vec<Program>> = OnceLock::new();
        EVERY.get_or_init(|| {
            let v = handlers("txt", true);
            v.into_iter().map(|(p, _)| p).collect()
        })
    }

    fn ask(how: ASSOCF, what: ASSOCSTR, of: &str, verb: PCWSTR) -> Option<String> {
        let of = HSTRING::from(of);
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let out = PWSTR(buf.as_mut_ptr());
        // SAFETY: 名字以零结尾；`n` 是缓冲区的长度，两个都活过这次调用。
        let r = unsafe { AssocQueryStringW(how, what, &of, verb, Some(out), &mut n) };
        // `n` 连着结尾的零。
        let text = buf.get(..(n as usize).saturating_sub(1))?;
        r.is_ok().then(|| String::from_utf16_lossy(text))
    }

    /// 问系统一个程序在哪儿、叫什么；不在了的不算。
    fn program(how: ASSOCF, of: &str, verb: PCWSTR) -> Option<Program> {
        let path = ask(how, ASSOCSTR_EXECUTABLE, of, verb)?;
        if !Path::new(&path).is_file() {
            return None;
        }
        let name = ask(how, ASSOCSTR_FRIENDLYAPPNAME, of, verb)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| called(&path));
        Some(Program { name, path })
    }

    fn is_own(p: &Program) -> bool {
        let own = std::env::current_exe().unwrap_or_default();
        file_name(&p.path) == file_name(&own.to_string_lossy())
            || file_name(&p.path) == "ariadne.exe"
    }

    /// 这台电脑上能打开这种格式的。要问系统，几十毫秒，在后台做。
    pub fn find(ext: &str) -> Found {
        if ext.is_empty() {
            return Found::default();
        }
        let Some(_com) = Com::start() else {
            return Found::default();
        };
        let tools = tools(ext);
        let mut all: Vec<Program> = handlers(ext, false).into_iter().map(|(p, _)| p).collect();
        // 装着、但没有登记这种格式的编辑软件。
        for t in tools {
            if all.iter().any(|p| is_tool(p, t)) {
                continue;
            }
            if let Some(p) = every().iter().find(|p| is_tool(p, t)) {
                all.push(p.clone());
            } else {
                let how = ASSOCF_INIT_BYEXENAME;
                all.extend(program(how, &format!("{t}.exe"), PCWSTR::null()));
            }
        }
        all.retain(|p| !is_own(p));
        let dot = format!(".{ext}");
        let edit = program(ASSOCF_NONE | ASSOCF_INIT_IGNOREUNKNOWN, &dot, w!("edit"));
        sorted(ext, all, edit.filter(|p| !is_own(p)))
    }

    /// 用这个程序打开文件。
    ///
    /// “打开方式”里有它就让系统照登记的办法打开（商店里的程序只能这样），不然直接运行它。
    pub fn hand(p: &Program, file: &Path) -> Result<(), String> {
        if crate::frame::rehearsed("交给编辑软件", file) {
            return Ok(());
        }
        let _com = Com::start().ok_or("COM")?;
        let ext = ext(file);
        let find = |all| handlers(&ext, all).into_iter().find(|(k, _)| same(k, p));
        let known = find(false).or_else(|| find(true)).map(|(_, h)| h);
        if let Some(h) = known {
            return invoke(&h, file).map_err(|e| e.message());
        }
        if !Path::new(&p.path).is_file() {
            return Err(t!("程序已不存在").into());
        }
        let (exe, file) = (HSTRING::from(&p.path), quoted(file));
        // SAFETY: 字符串都以零结尾，在调用期间一直活着；别的参数可以为空。
        let r =
            unsafe { ShellExecuteW(None, w!("open"), &exe, &file, PCWSTR::null(), SW_SHOWNORMAL) };
        // 大于 32 才是成功，这是从 16 位系统留下来的规矩。
        if r.0 as usize > 32 {
            Ok(())
        } else {
            Err(windows::core::Error::from_thread().message())
        }
    }

    /// 一个路径当一个参数。Windows 的文件名里不会有引号。
    fn quoted(file: &Path) -> HSTRING {
        let mut s = std::ffi::OsString::from("\"");
        s.push(file);
        s.push("\"");
        HSTRING::from(s.as_os_str())
    }

    fn invoke(h: &IAssocHandler, file: &Path) -> windows::core::Result<()> {
        let path = HSTRING::from(file);
        // SAFETY: 路径以零结尾；COM 已经在这个线程上开着。
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(&path, None) }?;
        // SAFETY: 接口还在；要的就是这个编号对应的接口。
        let data: IDataObject = unsafe { item.BindToHandler(None, &BHID_DataObject) }?;
        // SAFETY: 两个接口都还在，系统自己留着它要的。
        unsafe { h.Invoke(&data) }
    }
}

pub use system::{find, hand};

/// 用户自己挑的程序文件，就用文件的名字。
pub fn called(path: &str) -> String {
    let n = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let cut = n.len().saturating_sub(4);
    match n.get(cut..) {
        Some(e) if e.eq_ignore_ascii_case(".exe") => n[..cut].to_owned(),
        _ => n.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, path: &str) -> Program {
        Program {
            name: name.into(),
            path: path.into(),
        }
    }

    #[test]
    fn a_tool_is_known_by_its_file() {
        let is = |path: &str, tool| is_tool(&p("", path), tool);
        assert!(is(r"D:\Adobe\Photoshop.exe", "photoshop"));
        assert!(is(r"C:\GIMP 2\bin\gimp-2.10.exe", "gimp"));
        assert!(is(r"C:\MuseScore 4\bin\MuseScore4.exe", "musescore"));
        // 名字差一截的是另一个程序。
        assert!(!is(r"C:\Photos\photos.exe", "photo"));
        assert!(!is(r"C:\VS\codex.exe", "code"));
        assert!(!is(r"C:\Program Files\Photo\viewer.exe", "photo"));
        let shop = p("Microsoft Clipchamp", "Microsoft Clipchamp");
        assert!(is_tool(&shop, "microsoft clipchamp"));
    }

    #[test]
    fn editors_come_before_viewers() {
        let all = vec![
            p("看图", r"C:\v\viewer.exe"),
            p("画图", r"C:\w\mspaint.exe"),
            p("Photoshop", r"D:\a\Photoshop.exe"),
        ];
        let f = sorted("jpg", all.clone(), Some(p("画图", r"C:\W\MSPAINT.EXE")));
        let names: Vec<&str> = f.all.iter().map(|p| p.name.as_str()).collect();
        assert_eq!((names, f.sure), (vec!["Photoshop", "画图", "看图"], 2));
        assert_eq!(f.best().unwrap().name, "Photoshop");

        // 表里没有的软件，系统登记了“编辑”也算。
        let f = sorted("jpg", all[..1].to_vec(), Some(p("别的", r"C:\x\other.exe")));
        assert_eq!((f.best().unwrap().name.as_str(), f.sure), ("别的", 1));

        // 只有看图软件，不替用户决定。
        let f = sorted("jpg", all[..1].to_vec(), None);
        assert_eq!((f.best(), f.all.len()), (None, 1));
    }

    #[test]
    fn the_right_craft_for_each_type() {
        let first = |e: &str| tools(e).first().copied();
        assert_eq!(first("jpg"), Some("photoshop"));
        assert_eq!(first("svg"), Some("illustrator"));
        assert_eq!(first("cr3"), Some("lightroom"));
        assert_eq!(first("mid"), Some("musescore"));
        assert_eq!(first("docx"), Some("winword"));
        assert_eq!(first("csv"), Some("excel"));
        assert_eq!(first("rs"), Some("code"));
        assert_eq!(first("md"), Some("typora"));
        assert!(tools("svg").contains(&"notepad++"));
        assert!(!tools("mid").contains(&"audacity"));
        // 数据库不是文字，用文本编辑器一存就坏。
        assert!(!tools("sqlite").contains(&"notepad"));
        assert!(!tools("parquet").contains(&"notepad"));
        for c in CRAFTS {
            assert!(
                c.list.starts_with(' ') && c.list.ends_with(' '),
                "{}",
                c.list
            );
            for t in c.tools {
                assert_eq!(*t, t.to_lowercase());
            }
        }
    }

    /// 设置里每种格式都在，而且只归一行管。
    #[test]
    fn every_type_has_one_row() {
        let mut rows: Vec<&str> = SORTS.iter().flat_map(Sort::exts).collect();
        let mut all: Vec<&str> = crate::opens::GROUPS.iter().flat_map(|g| g.all()).collect();
        let lists = files::LISTS[0].list;
        all.retain(|e| !lists.split_whitespace().any(|l| l == *e));
        rows.sort_unstable();
        all.sort_unstable();
        assert_eq!(rows, all);
    }

    #[test]
    fn a_row_sets_all_its_types() {
        let mut s = Settings::default();
        let row = |e: &str| SORTS.iter().find(|t| t.exts().any(|x| x == e)).unwrap();
        let (one, two) = (p("甲", "a.exe"), p("乙", "b.exe"));
        assert_eq!(row("jpg").now(&s), Now::Auto);
        row("jpg").set(&mut s, Some(&one));
        assert_eq!(row("jpg").now(&s), Now::One(&one));
        assert_eq!(chosen(&s, "png"), Some(&one));
        assert_eq!(chosen(&s, "svg"), None);
        s.editors.insert("png".into(), two.clone());
        assert_eq!(row("jpg").now(&s), Now::Mixed);
        row("jpg").set(&mut s, None);
        assert_eq!(s, Settings::default());

        // 代码有几百种扩展名，都跟着文本；单独指定过的不跟。
        row("txt").set(&mut s, Some(&one));
        assert_eq!(chosen(&s, "rs"), Some(&one));
        s.editors.insert("rs".into(), two.clone());
        assert_eq!(chosen(&s, "rs"), Some(&two));
        assert_eq!(chosen(&s, "mp4"), None);
        assert_eq!(chosen(&s, "nosuch"), None);
    }

    #[test]
    fn an_updated_store_app_is_the_same() {
        let old = p("记事本", r"C:\WindowsApps\Notepad_1.0\Notepad.exe");
        let new = p("记事本", r"C:\WindowsApps\Notepad_2.0\Notepad.exe");
        assert!(same(&old, &new));
        assert!(!same(&old, &p("别的", r"C:\x\Notepad.exe")));
        assert_eq!(called(r"C:\Tools\My Editor.EXE"), "My Editor");
    }

    /// 指定过的程序后来卸载了，要说出来。
    #[test]
    fn a_missing_program_is_reported() {
        let gone = p("没有了", r"C:\nowhere\gone-editor.exe");
        assert!(hand(&gone, Path::new(r"C:\nowhere\a.ariadne-test")).is_err());
    }

    /// 真的交出去一次：`PROG` 是程序，`FILE` 是文件。会启动程序，要在看不见的桌面上跑。
    #[test]
    #[ignore = "会启动别的程序"]
    fn hand_it_over() {
        let get = |k| std::env::var(k).unwrap();
        let path = get("PROG");
        let r = hand(&p(&called(&path), &path), Path::new(&get("FILE")));
        println!("交出去：{r:?}");
        r.unwrap();
    }

    /// 看这台电脑上找到了什么：`cargo test -- --ignored --nocapture what_is_here`。
    #[test]
    #[ignore = "结果随电脑而变"]
    fn what_is_here() {
        for e in std::env::var("EXTS").unwrap_or("jpg".into()).split(' ') {
            let t = std::time::Instant::now();
            let f = find(e);
            let names: Vec<&str> = f.all.iter().map(|p| p.name.as_str()).collect();
            let (sure, more) = names.split_at(f.sure);
            println!(
                "{e} {:.0?}：{} ｜ {}",
                t.elapsed(),
                sure.join("、"),
                more.join("、")
            );
        }
    }
}
